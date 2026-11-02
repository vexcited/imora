// search results in justified rows, in the order the server ranked them. only the rows near the
// viewport are mounted, and the next page loads once the end comes into view.

import type { JSX } from "@solidjs/web";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";

import Spinner from "../components/Spinner";
import type { TimelineAsset } from "../timeline/api";
import { justify } from "../timeline/layout";
import { type PlacedTile, type Selection, Thumbnail } from "../timeline/Timeline";

export type ResultsController = { reveal: (id: string) => void };

type Props = {
  assets: TimelineAsset[];
  loading: boolean;
  hasMore: boolean;
  onMore: () => void;
  header?: JSX.Element;
  empty?: JSX.Element;
  selection?: Selection;
  onOpen?: (asset: TimelineAsset) => void;
  controller?: (controller: ResultsController) => void;
  /** the key or slug of a shared link, its thumbnails need it. */
  share?: Record<string, string>;
};

export default function ResultsGrid(props: Props) {
  let scroller!: HTMLDivElement;
  let header!: HTMLDivElement;
  const [width, setWidth] = createSignal(0);
  const [viewport, setViewport] = createSignal(0);
  const [scrollTop, setScrollTop] = createSignal(0);
  const [gridTop, setGridTop] = createSignal(0);

  const padding = () => (width() < 640 ? 12 : 28);
  const inner = () => Math.max(0, width() - padding() * 2);
  const rowHeight = () => (width() < 640 ? 112 : width() < 1100 ? 180 : 220);
  const gap = () => (width() < 640 ? 2 : 4);
  const rows = createMemo(() =>
    inner() ? justify(props.assets, inner(), rowHeight(), gap()) : { rows: [], height: 0 },
  );

  const tiles = createMemo(() => {
    const top = scrollTop() - gridTop() - viewport() * 0.75;
    const bottom = scrollTop() - gridTop() + viewport() * 1.75;
    const placed: PlacedTile[] = [];
    for (const row of rows().rows) {
      if (row.top + row.height < top || row.top > bottom) continue;
      for (const tile of row.tiles) placed.push({ ...tile, top: row.top });
    }
    return placed;
  });

  // the next page loads once the end is less than a screen away.
  const nearEnd = createMemo(
    () => props.hasMore && !props.loading && scrollTop() + viewport() * 2 > gridTop() + rows().height,
  );

  props.controller?.({
    reveal(id) {
      const row = rows().rows.find((r) => r.tiles.some((tile) => tile.asset.id === id));
      if (!row) return;
      const top = gridTop() + row.top;
      if (top < scroller.scrollTop || top + row.height > scroller.scrollTop + viewport()) {
        scroller.scrollTop = top - (viewport() - row.height) / 2;
      }
    },
  });

  onSettled(() => {
    const observer = new ResizeObserver(([entry]) => {
      setWidth(entry.contentRect.width);
      setViewport(entry.contentRect.height);
    });
    observer.observe(scroller);
    const headerObserver = new ResizeObserver(() => setGridTop(header.offsetHeight));
    headerObserver.observe(header);
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setScrollTop(scroller.scrollTop));
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      observer.disconnect();
      headerObserver.disconnect();
      scroller.removeEventListener("scroll", onScroll);
      cancelAnimationFrame(frame);
    };
  });

  return (
    <div ref={scroller} class="timeline-scroller absolute inset-0 overflow-y-auto overflow-x-hidden">
      <div ref={header}>{props.header}</div>
      <Show when={props.assets.length || props.loading} fallback={props.empty}>
        <div
          class="relative"
          style={{ height: `${rows().height}px`, "margin-left": `${padding()}px`, width: `${inner()}px` }}
        >
          <For each={tiles()} keyed={(tile) => tile.asset.id}>
            {(tile) => (
              <Thumbnail tile={tile()} selection={props.selection} share={props.share} onOpen={props.onOpen} />
            )}
          </For>
        </div>
        <Show when={props.loading}>
          <div class="grid h-32 place-items-center">
            <Spinner />
          </div>
        </Show>
        <Show when={nearEnd()}>
          <LoadMore onMore={props.onMore} />
        </Show>
      </Show>
    </div>
  );
}

/** asks for the next page when mounted, once per mount. */
function LoadMore(props: { onMore: () => void }) {
  onSettled(() => props.onMore());
  return null;
}
