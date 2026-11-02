import { Title } from "@solidjs/meta";
import { useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, Show, untrack } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconFilter from "~icons/tabler/adjustments-horizontal";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconSearchOff from "~icons/tabler/search-off";
import IconX from "~icons/tabler/x";

import AlbumPicker from "../albums/AlbumPicker";
import { albums, type Album } from "../albums/api";
import SelectionBar from "../components/SelectionBar";
import { toast } from "../components/Toast";
import { people } from "../people/api";
import { getMe } from "../queries";
import { type Filters, search, type SearchTerms, toTile } from "../search/api";
import FilterPanel from "../search/FilterPanel";
import { resolveNames } from "../search/names";
import ResultsGrid, { type ResultsController } from "../search/ResultsGrid";
import { flashTile } from "../timeline/Timeline";
import { chips, readTerms, rememberSearch, searchUrl, textOf } from "../search/terms";
import { downloadArchive, formatBytes, sharedLinks } from "../sharing/api";
import LinkDialog from "../sharing/LinkDialog";
import type { TimelineAsset } from "../timeline/api";
import { createSelection } from "../timeline/selection";
import type { Asset } from "../viewer/api";
import Viewer from "../viewer/Viewer";

const language = () => navigator.language.split("-")[0] || undefined;

/** the names behind the ids chips show, people, tags and albums. */
export default function Search() {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const [searchParams] = useSearchParams<{ query?: string }>();
  const user = createMemo(() => getMe());
  const terms = createMemo(() => readTerms(searchParams.query as string | undefined));
  const [results, setResults] = createSignal<Asset[]>([]);
  const [nextPage, setNextPage] = createSignal<number | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [filters, setFilters] = createSignal<Filters>();
  const [names, setNames] = createSignal<Record<string, string>>({});
  const [filtering, setFiltering] = createSignal(false);
  const [picking, setPicking] = createSignal(false);
  const [sharing, setSharing] = createSignal<string[]>();
  const picked = createSelection();
  const tiles = createMemo(() => results().map(toTile));
  let grid: ResultsController | undefined;
  let opened = false;
  // a page load belongs to one set of terms, answers for older terms are dropped.
  let generation = 0;

  const query = () => (searchParams.query ? `?${new URLSearchParams({ query: searchParams.query as string })}` : "");
  const update = (next: SearchTerms) => navigate(searchUrl(next), { replace: true });

  const load = async (page: number, forTerms = untrack(terms)) => {
    const current = ++generation;
    setLoading(true);
    setError(undefined);
    try {
      const result = await search.page(forTerms, page, language());
      if (current !== generation) return;
      setResults((list) =>
        page === 1 ? result.items : [...list, ...result.items.filter((a) => !list.some((b) => b.id === a.id))],
      );
      setNextPage(result.nextPage ? Number(result.nextPage) : null);
    } catch (e) {
      if (current === generation) setError((e as Error).message);
    } finally {
      if (current === generation) setLoading(false);
    }
  };

  // gallery's `?at=<id>`: pages load until the asset shows up, ten at most, then it is scrolled to.
  let seeking = new URLSearchParams(window.location.search).get("at");
  const frame = () => new Promise((done) => requestAnimationFrame(done));
  const seek = async () => {
    for (let pages = 0; seeking && pages < 10; pages++) {
      await frame();
      const id = seeking;
      if (tiles().some((tile) => tile.id === id)) {
        seeking = null;
        await frame();
        grid?.reveal(id);
        await frame();
        flashTile(document, id);
        return;
      }
      if (!nextPage()) break;
      await load(nextPage()!);
    }
    seeking = null;
  };

  createEffect(terms, (current) => {
    setResults([]);
    setNextPage(null);
    setFilters(undefined);
    picked.clear();
    void load(1, current).then(seek);
    search.filters(current, language()).then(setFilters, () => undefined);
    resolveNames(current).then(setNames);
  });

  const more = () => {
    const page = nextPage();
    if (page && !loading()) void load(page);
  };

  const active = createMemo(() => chips(terms(), names()));
  const heading = createMemo(() => {
    const { text } = textOf(terms());
    if (text) return text;
    if (terms().queryAssetId) return "Similar photos";
    return active()[0]?.label ?? "Search";
  });

  // the viewer walks the results, loading the next page at the end of the list.
  const neighbor = async (id: string, step: 1 | -1) => {
    let list = tiles();
    let index = list.findIndex((tile) => tile.id === id);
    if (index < 0) return undefined;
    while (step > 0 && index + step >= list.length && nextPage()) {
      await load(nextPage()!);
      list = tiles();
    }
    return list[index + step];
  };

  const open = (asset: TimelineAsset) => {
    opened = true;
    navigate(`/search/photos/${asset.id}${query()}`);
  };

  const remove = (ids: string[]) => setResults((list) => list.filter((asset) => !ids.includes(asset.id)));

  const addTo = async (album: Album) => {
    setPicking(false);
    const added = (await albums.addAssets(album.id, picked.ids())).filter((r) => r.success).length;
    picked.clear();
    toast(
      added ? `Added ${added} to ${album.albumName || "the album"}` : `Already in ${album.albumName || "the album"}`,
    );
  };

  const download = async () => {
    try {
      const info = await downloadArchive("photos", { assetIds: picked.ids() });
      toast(`Downloading ${formatBytes(info.totalSize)}`);
      picked.clear();
    } catch (e) {
      toast((e as Error).message);
    }
  };

  const header = (
    <div class="px-3 pb-4 pt-6 sm:px-7">
      <div class="flex items-start justify-between gap-4">
        <div class="min-w-0">
          <p class="text-[13px] font-medium muted">
            <Show when={!loading() || results().length} fallback="Searching…">
              <Show
                when={filters()?.total !== undefined}
                fallback={`${results().length}${nextPage() ? "+" : ""} results`}
              >
                {filters()!.total} results
              </Show>
            </Show>
          </p>
          <h1 class="display truncate text-[28px] sm:text-[34px]">{heading()}</h1>
        </div>
        <button class="btn-secondary shrink-0 px-4 py-2 text-sm" onClick={() => setFiltering(true)}>
          <IconFilter class="size-4.5" />
          Filters
        </button>
      </div>
      <Show when={active().length}>
        <div class="mt-4 flex flex-wrap gap-2">
          <For each={active()} keyed={(chip) => chip.key}>
            {(chip) => (
              <span class="inline-flex items-center gap-1 rounded-full bg-amethyst/12 py-1 pl-3 pr-1 text-[13px] font-medium text-grape dark:(bg-wisteria/15 text-wisteria)">
                {chip().label}
                <button
                  class="grid size-5.5 place-items-center rounded-full transition hover:bg-amethyst/20"
                  aria-label={`Remove ${chip().label}`}
                  onClick={() => update(chip().remove(terms()))}
                >
                  <IconX class="size-3.5" />
                </button>
              </span>
            )}
          </For>
        </div>
      </Show>
      <Show when={error()}>
        {(message) => <p class="mt-4 text-sm text-danger dark:text-danger-dark">{message()}</p>}
      </Show>
    </div>
  );

  return (
    <>
      <Title>{`${heading()} · Search · Imora`}</Title>
      <Show when={user()}>
        {(user) => (
          <>
            <div class="stage">
              <ResultsGrid
                assets={tiles()}
                loading={loading()}
                hasMore={!!nextPage()}
                onMore={more}
                header={header}
                selection={picked.selection}
                onOpen={open}
                controller={(bound) => (grid = bound)}
                empty={
                  <div class="flex flex-col items-center gap-3 px-6 py-20 text-center muted">
                    <IconSearchOff class="size-10" />
                    <p class="text-[15px]">No photos match this search.</p>
                    <Show when={active().length > 1}>
                      <p class="text-sm">Try removing a filter.</p>
                    </Show>
                  </div>
                }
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
            <FilterPanel
              open={filtering()}
              terms={terms()}
              filters={filters()}
              language={language()}
              onChange={(next) => {
                rememberSearch(next);
                update(next);
              }}
              onClose={() => setFiltering(false)}
            />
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
            <AlbumPicker
              userId={user().id}
              open={picking()}
              onClose={() => setPicking(false)}
              onPick={addTo}
              onCreate={async (name) => {
                setPicking(false);
                const album = await albums.create(name, picked.ids());
                picked.clear();
                navigate(`/albums/${album.id}`);
              }}
            />
            <Show when={params.assetId}>
              {(id) => (
                <Viewer
                  id={id()}
                  me={user()}
                  neighbor={neighbor}
                  onNavigate={(next) => navigate(`/search/photos/${next}${query()}`, { replace: true })}
                  onClose={(last) => {
                    if (opened) {
                      opened = false;
                      history.back();
                    } else navigate(`/search${query()}`, { replace: true });
                    requestAnimationFrame(() => grid?.reveal(last));
                  }}
                  // results only hold one visibility, anything moved out of it leaves.
                  leaves={(change) =>
                    change === "trash" || (change === "archive") !== (terms().visibility === "archive")
                  }
                  onRemoved={remove}
                />
              )}
            </Show>
          </>
        )}
      </Show>
    </>
  );
}
