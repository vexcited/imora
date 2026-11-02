import type { JSX } from "@solidjs/web";
import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import { thumbHashToDataURL } from "thumbhash";
import IconCheck from "~icons/tabler/circle-check-filled";
import IconCircle from "~icons/tabler/circle";
import IconHeart from "~icons/tabler/heart-filled";
import IconLive from "~icons/tabler/live-photo";
import IconPhotoOff from "~icons/tabler/photo-off";
import IconPlay from "~icons/tabler/player-play-filled";
import IconStack from "~icons/tabler/stack-2";

import Spinner from "../components/Spinner";
import { batched, on } from "../realtime";
import { assets as assetApi, type Asset } from "../viewer/api";
import { zoomFrom } from "../viewer/zoom";
import {
  getBucket,
  getBuckets,
  shareParams,
  thumbnailUrl,
  type Bucket,
  type TimelineAsset,
  type TimelineOptions,
} from "./api";
import { formatDay, formatMonth } from "./format";
import { layoutTimeline, sectionAt, type Metrics, type Section } from "./layout";
import Scrubber, { scrubberWidth, type ScrubberMonth, type ScrubberPosition } from "./Scrubber";

function metricsFor(width: number): Metrics {
  const compact = width < 640;
  return {
    width,
    rowHeight: compact ? 112 : width < 1100 ? 180 : 220,
    gap: compact ? 2 : 4,
    monthHeader: compact ? 56 : 76,
    dayHeader: compact ? 34 : 40,
    sectionGap: compact ? 12 : 20,
  };
}

/** marks a tile for a moment, where gallery's `?at=` focuses it. */
export function flashTile(root: ParentNode, id: string) {
  root
    .querySelector(`[data-asset="${id}"]`)
    ?.animate([{ boxShadow: "inset 0 0 0 3px #ab73f2" }, { boxShadow: "inset 0 0 0 3px transparent" }], {
      duration: 1800,
      easing: "ease-out",
    });
}

const placeholders = new Map<string, string>();
export function placeholder(thumbhash: string) {
  let url = placeholders.get(thumbhash);
  if (!url) {
    url = thumbHashToDataURL(Uint8Array.from(atob(thumbhash), (c) => c.charCodeAt(0)));
    placeholders.set(thumbhash, url);
  }
  return url;
}

const formatDuration = (ms: number) => {
  const seconds = Math.round(ms / 1000);
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const rest = String(seconds % 60).padStart(2, "0");
  return hours ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
};

type LiveChange = { kind: "add" | "update"; asset: Asset } | { kind: "remove"; id: string } | { kind: "refresh" };

export type PlacedTile = { asset: TimelineAsset; top: number; left: number; width: number; height: number };
type PlacedHeader = { key: string; top: number; text: string; kind: "month" | "day"; count?: number };

/** which assets are picked, for pages that act on several assets at once. */
export type Selection = {
  isSelected: (id: string) => boolean;
  toggle: (asset: TimelineAsset) => void;
  /** once something is picked, a click anywhere on a tile toggles it. */
  active: () => boolean;
};

export function Thumbnail(props: {
  tile: PlacedTile;
  selection?: Selection;
  share?: Record<string, string>;
  onOpen?: (asset: TimelineAsset) => void;
  /** replaces the click, the geolocation utility picks points and selects with it. */
  onClick?: (asset: TimelineAsset) => void;
  overlay?: (asset: TimelineAsset) => JSX.Element;
}) {
  const [loaded, setLoaded] = createSignal(false);
  // a fresh upload is listed before its thumbnail exists, so a missing one is asked for again.
  const [attempt, setAttempt] = createSignal(0);
  const asset = () => props.tile.asset;
  const selected = () => props.selection?.isSelected(asset().id) ?? false;
  const source = () => {
    const url = thumbnailUrl(asset(), props.share);
    return attempt() ? `${url}${url.includes("?") ? "&" : "?"}retry=${attempt()}` : url;
  };

  return (
    <div
      class={[
        "timeline-tile group absolute overflow-hidden bg-well dark:bg-panel-raised",
        { "cursor-pointer": !!props.selection || !!props.onOpen },
      ]}
      style={{
        // the translate property, so a hover scale grows the tile around its own center.
        translate: `${props.tile.left}px ${props.tile.top}px`,
        width: `${props.tile.width}px`,
        height: `${props.tile.height}px`,
        "background-image": asset().thumbhash && !selected() ? `url(${placeholder(asset().thumbhash!)})` : undefined,
        "background-size": "cover",
      }}
      data-asset={asset().id}
      data-selected={selected() ? "" : void 0}
      onClick={() => {
        if (props.onClick) props.onClick(asset());
        else if (props.selection?.active()) props.selection.toggle(asset());
        else if (props.onOpen) {
          if (asset().isImage) zoomFrom(asset().id);
          props.onOpen(asset());
        }
      }}
    >
      <img
        class={[
          "size-full object-cover transition-[opacity,transform,border-radius] duration-200",
          { "opacity-0": !loaded(), "scale-[0.86] rounded-xl": selected() },
        ]}
        src={source()}
        alt=""
        decoding="async"
        draggable="false"
        onLoad={() => setLoaded(true)}
        onError={() => {
          if (attempt() < 5) setTimeout(() => setAttempt((n) => n + 1), 2000 * (attempt() + 1));
        }}
      />
      <div class="tile-badges absolute right-1.5 top-1.5 flex gap-1">
        <Show when={!asset().isImage && asset().duration !== null}>
          <span class="tile-badge">
            {formatDuration(asset().duration!)}
            <IconPlay class="size-3" />
          </span>
        </Show>
        <Show when={asset().stackCount}>
          <span class="tile-badge">
            {asset().stackCount}
            <IconStack class="size-3.5" />
          </span>
        </Show>
      </div>
      <Show when={asset().livePhotoVideoId}>
        <span class="tile-badge bottom-1.5 right-1.5 px-1">
          <IconLive class="size-3.5" />
        </span>
      </Show>
      <Show when={asset().isFavorite}>
        <IconHeart class="absolute bottom-1.5 left-1.5 size-4 text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.6)]" />
      </Show>
      {props.overlay?.(asset())}
      <Show when={props.selection}>
        {(selection) => (
          <button
            type="button"
            class={[
              "absolute left-1.5 top-1.5 grid size-7 place-items-center rounded-full transition focus-visible:opacity-100",
              selected() || selection().active() ? "opacity-100" : "opacity-0 group-hover:opacity-100",
            ]}
            aria-label={selected() ? "Deselect" : "Select"}
            aria-pressed={selected() ? "true" : "false"}
            onClick={(event) => {
              event.stopPropagation();
              selection().toggle(asset());
            }}
          >
            <Show
              when={selected()}
              fallback={<IconCircle class="size-6 text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.6)]" />}
            >
              <span class="grid size-6 place-items-center rounded-full bg-white">
                <IconCheck class="size-6 text-grape dark:text-amethyst" />
              </span>
            </Show>
          </button>
        )}
      </Show>
    </div>
  );
}

/** what pages and the viewer can ask of a mounted timeline. */
export type TimelineController = {
  /**
   * the asset `step` places after or before `id`, loading months as needed.
   * `month` is the asset's bucket, `2024-06-01`, for assets opened before their month loaded.
   */
  neighbor: (id: string, step: 1 | -1, month?: string) => Promise<TimelineAsset | undefined>;
  find: (id: string) => TimelineAsset | undefined;
  /** scrolls until the asset is on screen. */
  reveal: (id: string) => void;
  /** gallery's `?at=`: loads the asset's month, scrolls to it and marks it for a moment. */
  show: (id: string) => Promise<void>;
  /** drops assets that left this timeline, like trashed or archived ones. */
  remove: (ids: string[]) => void;
  /** fetches every loaded month again, after changes like stacking that reshape them. */
  refresh: () => void;
};

type TimelineProps = {
  options: TimelineOptions;
  /** scrolls with the grid, above the first month. */
  header?: JSX.Element;
  /** a header that shows how many assets the timeline holds. */
  heading?: (total: () => number | undefined) => JSX.Element;
  empty?: JSX.Element;
  selection?: Selection;
  onOpen?: (asset: TimelineAsset) => void;
  onTileClick?: (asset: TimelineAsset) => void;
  /** drawn over each tile, the geolocation utility's location badges. */
  tileOverlay?: (asset: TimelineAsset) => JSX.Element;
  controller?: (controller: TimelineController) => void;
};

export default function Timeline(props: TimelineProps) {
  let scroller!: HTMLDivElement;
  let header!: HTMLDivElement;
  // the grid starts below the header, positions in the layout are relative to it.
  const [gridTop, setGridTop] = createSignal(0);
  const [buckets, setBuckets] = createSignal<Bucket[]>();
  const [error, setError] = createSignal<string>();
  const [loaded, setLoaded] = createSignal(new Map<string, TimelineAsset[]>());
  const [width, setWidth] = createSignal(0);
  const [viewport, setViewport] = createSignal(0);
  const [scrollTop, setScrollTop] = createSignal(0);
  const pending = new Set<string>();

  const coarseQuery = window.matchMedia("(pointer: coarse)");
  const [coarse, setCoarse] = createSignal(coarseQuery.matches);
  const [scrolling, setScrolling] = createSignal(false);
  const contentTop = () => Math.max(0, scrollTop() - gridTop());

  const padding = () => (width() < 640 ? 12 : 28);
  // room on the right for the scrubber, like gallery's `scrubberWidth` margin.
  const gutter = () => scrubberWidth(coarse());
  const metrics = createMemo(() => metricsFor(Math.max(0, width() - padding() - gutter())));
  const layout = createMemo(() => layoutTimeline(buckets() ?? [], loaded(), metrics()));

  // keeps the section under the top edge in place when heights above it change.
  let previous: Section[] = [];
  const anchored = createMemo(() => {
    const next = layout();
    const offset = untrack(gridTop);
    const top = (scroller?.scrollTop ?? 0) - offset;
    if (previous.length && next.sections.length === previous.length && top > 0) {
      const index = sectionAt(previous, top);
      const within = top - previous[index].top;
      const target = next.sections[index].top + Math.min(within, next.sections[index].height);
      if (Math.abs(target - top) > 0.5) queueMicrotask(() => (scroller.scrollTop = target + offset));
    }
    previous = next.sections;
    return next;
  });

  // gallery sizes the scrubber once per width from the heights known at that time,
  // loading months later changes the grid but not the scrubber.
  const scrubberMonths = createMemo(() => {
    const list = buckets() ?? [];
    const current = metrics();
    return untrack(() => {
      const { sections, height } = layoutTimeline(list, loaded(), current);
      const months: ScrubberMonth[] = sections.map((section) => ({
        key: section.bucket.timeBucket,
        title: formatMonth(section.date),
        year: section.date.getUTCFullYear(),
        height: section.height,
      }));
      return { months, height };
    });
  });

  // `handleTimelineScroll`: the month at the top of the viewport and how far into it we are,
  // with month heights scaled so the last month ends when the scroll does.
  const position = createMemo<ScrubberPosition>(
    () => {
      const { sections, height } = anchored();
      const maxScrollPercent = height > 0 ? (height - viewport()) / height : 0;
      if (maxScrollPercent < 0.5) {
        const maxScroll = height - viewport();
        return { monthPercent: 0, overallPercent: maxScroll > 0 ? Math.min(1, contentTop() / maxScroll) : 0 };
      }
      let top = contentTop();
      for (let i = 0; i < sections.length; i++) {
        const next = top - sections[i].height * maxScrollPercent;
        if (next < -1) {
          const percent = Math.max(0, top / (sections[i].height * maxScrollPercent));
          if (percent > 0.9999 && i + 1 < sections.length - 1) {
            return { month: sections[i + 1].bucket.timeBucket, monthPercent: 0, overallPercent: 0 };
          }
          return { month: sections[i].bucket.timeBucket, monthPercent: percent, overallPercent: 0 };
        }
        top = next;
      }
      return { month: sections.at(-1)?.bucket.timeBucket, monthPercent: 1, overallPercent: 0 };
    },
    {
      // a new object every run, equal when the three numbers are, so the scrubber only hears real moves.
      equals: (a, b) =>
        a.month === b.month && a.monthPercent === b.monthPercent && a.overallPercent === b.overallPercent,
    },
  );

  // `onScrub`: jumps to the same percentage of the real month.
  const scrub = ({ month, monthPercent, overallPercent }: ScrubberPosition) => {
    const { sections, height } = anchored();
    const maxScrollPercent = height > 0 ? (height - viewport()) / height : 0;
    const section = sections.find((s) => s.bucket.timeBucket === month);
    if (!section || maxScrollPercent < 0.5) {
      scroller.scrollTop = maxScrollPercent * overallPercent * height + gridTop();
      return;
    }
    scroller.scrollTop = (section.top + section.height * monthPercent) * maxScrollPercent + gridTop();
  };

  const nearby = createMemo(() => {
    const { sections } = anchored();
    const top = contentTop() - viewport();
    const bottom = contentTop() + viewport() * 2;
    if (!sections.length) return [];
    const first = sectionAt(sections, Math.max(0, top));
    const visible: Section[] = [];
    for (let i = first; i < sections.length && sections[i].top < bottom; i++) visible.push(sections[i]);
    return visible;
  });

  const load = (section: Section) => {
    const key = section.bucket.timeBucket;
    if (section.loaded || pending.has(key)) return;
    pending.add(key);
    getBucket(props.options, key)
      .then((assets) => setLoaded((map) => new Map(map).set(key, assets)))
      .catch((error) => setError(error.message))
      .finally(() => pending.delete(key));
  };

  const tiles = createMemo(() => {
    const top = contentTop() - viewport() * 0.75;
    const bottom = contentTop() + viewport() * 1.75;
    const placed: PlacedTile[] = [];
    for (const section of nearby()) {
      if (!section.loaded) {
        load(section);
        continue;
      }
      for (const day of section.days) {
        for (const row of day.rows) {
          const rowTop = section.top + day.top + row.top;
          if (rowTop + row.height < top || rowTop > bottom) continue;
          for (const tile of row.tiles) placed.push({ ...tile, top: rowTop, left: tile.left });
        }
      }
    }
    return placed;
  });

  const headers = createMemo(() => {
    const placed: PlacedHeader[] = [];
    for (const section of nearby()) {
      placed.push({
        key: section.bucket.timeBucket,
        top: section.top,
        text: formatMonth(section.date),
        kind: "month",
        count: section.bucket.count,
      });
      for (const day of section.days) {
        placed.push({
          key: `${section.bucket.timeBucket}/${day.key}`,
          top: section.top + day.top,
          text: formatDay(day.date),
          kind: "day",
        });
      }
    }
    return placed;
  });

  const total = createMemo(() => buckets()?.reduce((sum, bucket) => sum + bucket.count, 0));
  const skeletons = createMemo(() => nearby().filter((section) => !section.loaded));

  // the month list, which neighbor lookups can wait on before the grid mounted.
  const listed = untrack(() => getBuckets(props.options));

  function removeAssets(ids: string[]) {
    const gone = new Set(ids);
    const counts = new Map<string, number>();
    setLoaded((map) => {
      const next = new Map<string, TimelineAsset[]>();
      for (const [key, assets] of map) {
        const kept = assets.filter((asset) => !gone.has(asset.id));
        counts.set(key, assets.length - kept.length);
        next.set(key, kept);
      }
      return next;
    });
    setBuckets((list) =>
      list
        ?.map((bucket) => ({ ...bucket, count: bucket.count - (counts.get(bucket.timeBucket) ?? 0) }))
        .filter((bucket) => bucket.count > 0),
    );
  }

  const fetchBucket = async (key: string) => {
    const known = loaded().get(key);
    if (known) return known;
    const assets = await getBucket(props.options, key);
    setLoaded((map) => new Map(map).set(key, assets));
    return assets;
  };

  function reveal(id: string) {
    const { sections } = anchored();
    for (const section of sections) {
      for (const day of section.days) {
        for (const row of day.rows) {
          if (!row.tiles.some((tile) => tile.asset.id === id)) continue;
          const top = gridTop() + section.top + day.top + row.top;
          if (top < scroller.scrollTop || top + row.height > scroller.scrollTop + viewport()) {
            scroller.scrollTop = top - (viewport() - row.height) / 2;
          }
          return;
        }
      }
    }
  }

  untrack(() => props.controller)?.({
    async neighbor(id, step, month) {
      const list = buckets() ?? (await listed.catch(() => []));
      let index = list.findIndex((bucket) =>
        loaded()
          .get(bucket.timeBucket)
          ?.some((asset) => asset.id === id),
      );
      if (index < 0 && month) {
        index = list.findIndex((bucket) => bucket.timeBucket === month);
        if (index < 0 || !(await fetchBucket(month)).some((asset) => asset.id === id)) return undefined;
      }
      if (index < 0) return undefined;
      let assets = loaded().get(list[index].timeBucket)!;
      let position = assets.findIndex((asset) => asset.id === id) + step;
      while (position < 0 || position >= assets.length) {
        index += step;
        if (index < 0 || index >= list.length) return undefined;
        assets = await fetchBucket(list[index].timeBucket);
        position = step > 0 ? 0 : assets.length - 1;
      }
      return assets[position];
    },
    find(id) {
      for (const assets of loaded().values()) {
        const found = assets.find((asset) => asset.id === id);
        if (found) return found;
      }
    },
    reveal,
    remove: removeAssets,
    refresh: () => void applyChanges([{ kind: "refresh" }]),
    async show(id) {
      const asset = await assetApi.get(id).catch(() => undefined);
      const month = asset && monthOf(asset);
      const list = buckets() ?? (await listed.catch(() => []));
      if (!month || !list.some((bucket) => bucket.timeBucket === month)) return;
      await fetchBucket(month);
      // the month is laid out on the next frames.
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      reveal(id);
      await new Promise((done) => requestAnimationFrame(done));
      flashTile(scroller, id);
    },
  });

  // gallery's live updates: removals apply to every timeline, changed assets are refreshed where
  // they are shown, and new ones only land in timelines they match, `canInsertAssetFromLiveEvent`.
  // the months they touch are fetched again, so the server's own filters decide.
  const insertable = (asset: Asset) => {
    const options = props.options;
    const mismatched = (option: unknown, value: unknown) => option !== undefined && String(option) !== String(value);
    if (
      ["albumId", "personId", "spaceId", "timelineAlbumId", "timelineSpaceId", "key", "slug"].some(
        (key) => options[key],
      )
    )
      return false;
    if (mismatched(options.visibility, asset.visibility) || mismatched(options.isFavorite, asset.isFavorite))
      return false;
    if (mismatched(options.isTrashed, asset.isTrashed)) return false;
    if (options.tagId && !asset.tags?.some((tag) => tag.id === options.tagId)) return false;
    if (options.userId && !options.withPartners && asset.ownerId !== options.userId) return false;
    return true;
  };
  const monthOf = (asset: Asset) => {
    const date = props.options.orderBy === "createdAt" ? asset.createdAt : asset.localDateTime;
    return date ? `${date.slice(0, 7)}-01` : undefined;
  };
  const monthHolding = (id: string) => {
    for (const [key, assets] of loaded()) if (assets.some((asset) => asset.id === id)) return key;
  };
  const applyChanges = async (changes: LiveChange[]) => {
    const removed = changes.flatMap((change) => (change.kind === "remove" ? [change.id] : []));
    if (removed.length) removeAssets(removed);
    const months = new Set<string>();
    // trashed or restored photos can land in any month, every loaded one is fetched again.
    const refresh = changes.some((change) => change.kind === "refresh");
    if (refresh) for (const key of loaded().keys()) months.add(key);
    for (const change of changes) {
      if (change.kind === "remove" || change.kind === "refresh") continue;
      const holding = monthHolding(change.asset.id);
      if (!holding && !insertable(change.asset)) continue;
      if (holding) months.add(holding);
      const month = monthOf(change.asset);
      if (month) months.add(month);
    }
    if (!months.size && !refresh) return;
    try {
      const list = await getBuckets(props.options);
      const refreshed = await Promise.all(
        [...months]
          .filter((key) => loaded().has(key))
          .map(async (key) => [key, await getBucket(props.options, key)] as const),
      );
      setLoaded((map) => {
        const next = new Map(map);
        for (const [key, assets] of refreshed) next.set(key, assets);
        return next;
      });
      setBuckets(list);
    } catch (error) {
      setError((error as Error).message);
    }
  };

  onSettled(() => {
    const changes = batched<LiveChange>((items) => void applyChanges(items));
    const unsubscribe = [
      on("on_upload_success", (asset) => changes.push({ kind: "add", asset })),
      on("on_asset_update", (asset) => changes.push({ kind: "update", asset })),
      // the trash timeline gains what others lose, and loses what gets restored.
      on("on_asset_trash", (ids) =>
        props.options.isTrashed
          ? changes.push({ kind: "refresh" })
          : changes.push(...ids.map((id) => ({ kind: "remove" as const, id }))),
      ),
      on("on_asset_restore", (ids) =>
        props.options.isTrashed
          ? changes.push(...ids.map((id) => ({ kind: "remove" as const, id })))
          : changes.push({ kind: "refresh" }),
      ),
      on("on_asset_delete", (id) => changes.push({ kind: "remove", id })),
      // stacking decides which photos a stacked timeline shows.
      on("on_asset_stack_update", () => props.options.withStacked && changes.push({ kind: "refresh" })),
    ];
    return () => {
      changes.cancel();
      for (const off of unsubscribe) off();
    };
  });

  onSettled(() => {
    listed.then(setBuckets).catch((error) => setError(error.message));

    const observer = new ResizeObserver(([entry]) => {
      setWidth(entry.contentRect.width);
      setViewport(entry.contentRect.height);
    });
    observer.observe(scroller);
    const headerObserver = new ResizeObserver(() => setGridTop(header.offsetHeight));
    headerObserver.observe(header);

    let frame = 0;
    let idle = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setScrollTop(scroller.scrollTop));
      setScrolling(true);
      clearTimeout(idle);
      idle = window.setTimeout(() => setScrolling(false), 1000);
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    const onPointerType = () => setCoarse(coarseQuery.matches);
    coarseQuery.addEventListener("change", onPointerType);

    return () => {
      observer.disconnect();
      headerObserver.disconnect();
      scroller.removeEventListener("scroll", onScroll);
      coarseQuery.removeEventListener("change", onPointerType);
      cancelAnimationFrame(frame);
      clearTimeout(idle);
    };
  });

  return (
    <div class="absolute inset-0">
      <div ref={scroller} class="timeline-scroller h-full overflow-y-auto overflow-x-hidden">
        <div ref={header}>
          {props.header}
          {props.heading?.(total)}
        </div>
        <Show when={error()}>
          {(message) => <p class="px-6 py-10 text-center text-sm text-danger dark:text-danger-dark">{message()}</p>}
        </Show>

        <Show
          when={buckets()}
          fallback={
            <div class="grid h-64 place-items-center">
              <Spinner />
            </div>
          }
        >
          <Show
            when={buckets()!.length > 0}
            fallback={
              props.empty ?? (
                <div class="flex h-full flex-col items-center justify-center gap-3 text-center muted">
                  <IconPhotoOff class="size-10" />
                  <p class="text-[15px]">No photos yet.</p>
                </div>
              )
            }
          >
            <div
              class="relative"
              style={{
                height: `${anchored().height}px`,
                "margin-left": `${padding()}px`,
                width: `${metrics().width}px`,
              }}
            >
              <For each={headers()} keyed={(header) => header.key}>
                {(header) => (
                  <div
                    class={[
                      "absolute inset-x-0 flex items-end",
                      {
                        "display text-[22px] sm:text-[26px] pb-3": header().kind === "month",
                        "text-[13px] font-semibold muted pb-2.5": header().kind === "day",
                      },
                    ]}
                    style={{
                      transform: `translateY(${header().top}px)`,
                      height: `${header().kind === "month" ? metrics().monthHeader : metrics().dayHeader}px`,
                    }}
                  >
                    {header().text}
                  </div>
                )}
              </For>

              <For each={skeletons()} keyed={(section) => section.bucket.timeBucket}>
                {(section) => (
                  <div
                    class="timeline-skeleton absolute inset-x-0 rounded-2xl"
                    style={{
                      transform: `translateY(${section().top + metrics().monthHeader}px)`,
                      height: `${Math.max(0, section().height - metrics().monthHeader - metrics().sectionGap)}px`,
                    }}
                  />
                )}
              </For>

              <For each={tiles()} keyed={(tile) => tile.asset.id}>
                {(tile) => (
                  <Thumbnail
                    tile={tile()}
                    selection={props.selection}
                    share={shareParams(props.options)}
                    onOpen={props.onOpen}
                    onClick={props.onTileClick}
                    overlay={props.tileOverlay}
                  />
                )}
              </For>
            </div>
          </Show>
        </Show>
      </div>

      <Show when={(buckets()?.length ?? 0) > 0}>
        <Scrubber
          months={scrubberMonths().months}
          timelineHeight={scrubberMonths().height}
          height={viewport()}
          position={position()}
          scrolling={scrolling()}
          coarse={coarse()}
          onScrub={scrub}
        />
      </Show>
    </div>
  );
}
