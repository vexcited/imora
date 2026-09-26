import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import { thumbHashToDataURL } from "thumbhash";
import IconHeart from "~icons/tabler/heart-filled";
import IconLive from "~icons/tabler/live-photo";
import IconPhotoOff from "~icons/tabler/photo-off";
import IconPlay from "~icons/tabler/player-play-filled";
import IconStack from "~icons/tabler/stack-2";

import Spinner from "../components/Spinner";
import { getBucket, getBuckets, thumbnailUrl, type Bucket, type TimelineAsset, type TimelineOptions } from "./api";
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

const placeholders = new Map<string, string>();
function placeholder(thumbhash: string) {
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

type PlacedTile = { asset: TimelineAsset; top: number; left: number; width: number; height: number };
type PlacedHeader = { key: string; top: number; text: string; kind: "month" | "day"; count?: number };

function Thumbnail(props: { tile: PlacedTile }) {
  const [loaded, setLoaded] = createSignal(false);
  const asset = () => props.tile.asset;

  return (
    <div
      class="absolute overflow-hidden bg-well dark:bg-panel-raised"
      style={{
        transform: `translate(${props.tile.left}px, ${props.tile.top}px)`,
        width: `${props.tile.width}px`,
        height: `${props.tile.height}px`,
        "background-image": asset().thumbhash ? `url(${placeholder(asset().thumbhash!)})` : undefined,
        "background-size": "cover",
      }}
    >
      <img
        class={["size-full object-cover transition-opacity duration-300", { "opacity-0": !loaded() }]}
        src={thumbnailUrl(asset())}
        alt=""
        decoding="async"
        draggable={false}
        onLoad={() => setLoaded(true)}
      />
      <Show when={!asset().isImage && asset().duration !== null}>
        <span class="tile-badge right-1.5 top-1.5">
          {formatDuration(asset().duration!)}
          <IconPlay class="size-3" />
        </span>
      </Show>
      <Show when={asset().stackCount}>
        <span class="tile-badge right-1.5 top-1.5">
          {asset().stackCount}
          <IconStack class="size-3.5" />
        </span>
      </Show>
      <Show when={asset().livePhotoVideoId}>
        <span class="tile-badge left-1.5 top-1.5 px-1">
          <IconLive class="size-3.5" />
        </span>
      </Show>
      <Show when={asset().isFavorite}>
        <IconHeart class="absolute bottom-1.5 left-1.5 size-4 text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.6)]" />
      </Show>
    </div>
  );
}

export default function Timeline(props: { options: TimelineOptions }) {
  let scroller!: HTMLDivElement;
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

  const padding = () => (width() < 640 ? 12 : 28);
  // room on the right for the scrubber, like gallery's `scrubberWidth` margin.
  const gutter = () => scrubberWidth(coarse());
  const metrics = createMemo(() => metricsFor(Math.max(0, width() - padding() - gutter())));
  const layout = createMemo(() => layoutTimeline(buckets() ?? [], loaded(), metrics()));

  // keeps the section under the top edge in place when heights above it change.
  let previous: Section[] = [];
  const anchored = createMemo(() => {
    const next = layout();
    const top = scroller?.scrollTop ?? 0;
    if (previous.length && next.sections.length === previous.length && top > 0) {
      const index = sectionAt(previous, top);
      const offset = top - previous[index].top;
      const target = next.sections[index].top + Math.min(offset, next.sections[index].height);
      if (Math.abs(target - top) > 0.5) queueMicrotask(() => (scroller.scrollTop = target));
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
  const position = createMemo<ScrubberPosition>(() => {
    const { sections, height } = anchored();
    const maxScrollPercent = height > 0 ? (height - viewport()) / height : 0;
    if (maxScrollPercent < 0.5) {
      const maxScroll = height - viewport();
      return { monthPercent: 0, overallPercent: maxScroll > 0 ? Math.min(1, scrollTop() / maxScroll) : 0 };
    }
    let top = scrollTop();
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
  });

  // `onScrub`: jumps to the same percentage of the real month.
  const scrub = ({ month, monthPercent, overallPercent }: ScrubberPosition) => {
    const { sections, height } = anchored();
    const maxScrollPercent = height > 0 ? (height - viewport()) / height : 0;
    const section = sections.find((s) => s.bucket.timeBucket === month);
    if (!section || maxScrollPercent < 0.5) {
      scroller.scrollTop = maxScrollPercent * overallPercent * height;
      return;
    }
    scroller.scrollTop = (section.top + section.height * monthPercent) * maxScrollPercent;
  };

  const nearby = createMemo(() => {
    const { sections } = anchored();
    const top = scrollTop() - viewport();
    const bottom = scrollTop() + viewport() * 2;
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
    const top = scrollTop() - viewport() * 0.75;
    const bottom = scrollTop() + viewport() * 1.75;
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

  const skeletons = createMemo(() => nearby().filter((section) => !section.loaded));

  onSettled(() => {
    getBuckets(props.options)
      .then(setBuckets)
      .catch((error) => setError(error.message));

    const observer = new ResizeObserver(([entry]) => {
      setWidth(entry.contentRect.width);
      setViewport(entry.contentRect.height);
    });
    observer.observe(scroller);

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
      scroller.removeEventListener("scroll", onScroll);
      coarseQuery.removeEventListener("change", onPointerType);
      cancelAnimationFrame(frame);
      clearTimeout(idle);
    };
  });

  return (
    <div class="fixed inset-x-0 bottom-0 top-14">
      <div ref={scroller} class="timeline-scroller h-full overflow-y-auto overflow-x-hidden">
        <Show when={error()}>
          {(message) => <p class="px-6 py-10 text-center text-sm text-danger dark:text-danger-dark">{message()}</p>}
        </Show>

        <Show
          when={buckets()}
          fallback={
            <div class="grid h-full place-items-center">
              <Spinner />
            </div>
          }
        >
          <Show
            when={buckets()!.length > 0}
            fallback={
              <div class="flex h-full flex-col items-center justify-center gap-3 text-center muted">
                <IconPhotoOff class="size-10" />
                <p class="text-[15px]">No photos yet.</p>
              </div>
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
                {(tile) => <Thumbnail tile={tile()} />}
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
