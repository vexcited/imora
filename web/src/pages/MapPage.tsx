// gallery's map page: every photo with a location, filtered like search. a cluster, or the photos in
// view, open a timeline beside the map, a single photo opens the viewer.

import { Title } from "@solidjs/meta";
import { useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import IconFilter from "~icons/tabler/adjustments-horizontal";
import IconX from "~icons/tabler/x";

import { toast } from "../components/Toast";
import { type Bounds, filteredMarkers, type MapMarker, readMapSettings, writeMapSettings } from "../map/api";
import MapView from "../map/MapView";
import { getFeatures, getMe } from "../queries";
import { search, type Filters, type SearchTerms } from "../search/api";
import FilterPanel from "../search/FilterPanel";
import { resolveNames } from "../search/names";
import { chips, readTerms } from "../search/terms";
import Timeline from "../timeline/Timeline";
import Viewer from "../viewer/Viewer";

const prefersDark = () => window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;

export default function MapPage() {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const [searchParams, setSearchParams] = useSearchParams<{ query?: string }>();
  const user = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const terms = createMemo(() => readTerms(searchParams.query));
  const [markers, setMarkers] = createSignal<MapMarker[]>();
  const [filters, setFilters] = createSignal<Filters>();
  const [names, setNames] = createSignal<Record<string, string>>({});
  const [filtering, setFiltering] = createSignal(false);
  const [area, setArea] = createSignal<Bounds>();
  const [settings, setSettings] = createSignal(readMapSettings());
  const dark = () => settings().allowDarkMode && prefersDark();

  // the map is off on this server, gallery sends the page back to photos.
  createEffect(features, (flags) => {
    if (flags && !flags.map) navigate("/photos", { replace: true });
  });

  // markers follow the filters, a newer answer wins over an older one.
  let token = 0;
  createEffect(terms, (current) => {
    const mine = ++token;
    filteredMarkers(current).then(
      (list) => mine === token && setMarkers(list),
      (error: Error) => {
        if (mine !== token) return;
        setMarkers([]);
        toast(error.message);
      },
    );
    search.filters(current).then(setFilters, () => undefined);
    resolveNames(current).then(setNames);
  });

  const update = (next: SearchTerms) =>
    setSearchParams({ query: Object.keys(next).length ? JSON.stringify(next) : undefined }, { replace: true });

  const active = createMemo(() => chips(terms(), names()));

  // `buildMapTimeBucketOptions`, the filters the timeline takes, within the chosen bounds.
  const panelOptions = createMemo(() => {
    const bounds = area();
    if (!bounds) return undefined;
    const current = terms();
    return {
      visibility: "timeline",
      withSharedSpaces: true,
      bbox: `${bounds.west},${bounds.south},${bounds.east},${bounds.north}`,
      isFavorite: current.isFavorite,
      personId: current.personIds?.length === 1 ? current.personIds[0] : undefined,
      tagId: current.tagIds?.length === 1 ? current.tagIds[0] : undefined,
      albumId: current.albumIds?.[0],
      isNotInAlbum: current.isNotInAlbum || undefined,
      isInAlbum: current.isInAlbum || undefined,
    };
  });

  const closeViewer = () => navigate(`/map${location.search}${location.hash}`, { replace: true });

  return (
    <>
      <Title>Map · Imora</Title>
      <div class="stage flex flex-col">
        <div class="flex items-center gap-3 border-b border-hairline px-4 py-2.5 dark:border-hairline-dark">
          <h1 class="display text-xl">Map</h1>
          <button
            class={["btn-quiet relative", { "text-grape dark:text-wisteria": active().length > 0 }]}
            onClick={() => setFiltering(true)}
          >
            <IconFilter class="size-4.5" />
            <span class="hidden sm:inline">Filters</span>
          </button>
          <div class="flex min-w-0 flex-1 flex-wrap gap-1.5">
            <For each={active()} keyed={(chip) => chip.key}>
              {(chip) => (
                <span class="inline-flex items-center gap-1 rounded-full bg-amethyst/12 py-0.5 pl-3 pr-1 text-[13px] font-medium text-grape dark:(bg-wisteria/15 text-wisteria)">
                  {chip().label}
                  <button
                    class="grid size-5 place-items-center rounded-full transition hover:bg-amethyst/20"
                    aria-label={`Remove ${chip().label}`}
                    onClick={() => update(chip().remove(terms()))}
                  >
                    <IconX class="size-3.5" />
                  </button>
                </span>
              )}
            </For>
          </div>
          <Show when={markers()}>
            <span class="shrink-0 text-[13px] muted">{markers()!.length.toLocaleString()} photos</span>
          </Show>
        </div>

        <div class="relative flex min-h-0 flex-1 flex-col sm:flex-row">
          <div class={["relative min-h-0", area() ? "h-1/2 w-full sm:h-full sm:w-2/3" : "flex-1"]}>
            <Show when={markers()}>
              <MapView
                markers={markers()!}
                hash
                dark={dark()}
                onPick={(id) => navigate(`/map/photos/${id}${location.search}${location.hash}`)}
                onArea={(_, bounds) => setArea(bounds)}
                onToggleTheme={() => {
                  const next = { ...settings(), allowDarkMode: !settings().allowDarkMode };
                  setSettings(next);
                  writeMapSettings(next);
                }}
              />
            </Show>
            <Show when={markers() && !markers()!.length && active().length}>
              <div class="pointer-events-none absolute inset-0 grid place-items-center">
                <p class="rounded-lg bg-white/90 px-4 py-3 text-sm shadow-sm dark:bg-black/70">No matching photos</p>
              </div>
            </Show>
          </div>
          <Show when={area() && user() && panelOptions()}>
            <div class="flex h-1/2 min-h-0 w-full flex-col border-t border-hairline sm:h-full sm:w-1/3 sm:border-l sm:border-t-0 dark:border-hairline-dark">
              <div class="flex items-center justify-between px-4 py-2">
                <h2 class="text-[15px] font-semibold">Photos in this area</h2>
                <button class="btn-quiet" aria-label="Close" onClick={() => setArea(undefined)}>
                  <IconX class="size-4.5" />
                </button>
              </div>
              <div class="relative min-h-0 flex-1">
                <Timeline
                  options={panelOptions()!}
                  onOpen={(asset) => navigate(`/map/photos/${asset.id}${location.search}${location.hash}`)}
                />
              </div>
            </div>
          </Show>
        </div>
      </div>

      <FilterPanel
        open={filtering()}
        terms={terms()}
        filters={filters()}
        onChange={update}
        onClose={() => setFiltering(false)}
      />

      <Show when={params.assetId && user()}>
        <Viewer
          id={params.assetId!}
          me={user()!}
          neighbor={async () => undefined}
          onNavigate={(id) => navigate(`/map/photos/${id}${location.search}${location.hash}`, { replace: true })}
          onClose={closeViewer}
          onRemoved={() => setSearchParams({ query: searchParams.query })}
        />
      </Show>
    </>
  );
}
