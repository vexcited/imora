import type { JSX } from "@solidjs/web";
import { createMemo, createSignal, For, onSettled } from "solid-js";

import type { TimelineAsset } from "../timeline/api";
import { justify } from "../timeline/layout";
import { type PlacedTile, type Selection, Thumbnail } from "../timeline/Timeline";
import { type CleanupAsset, toTile } from "./api";

/** cleanup photos in justified rows, drawn with the timeline's tiles. */
export default function Grid(props: {
  assets: CleanupAsset[];
  /** the row height the layout aims for, the timeline's when left out. */
  rowHeight?: number;
  selection?: Selection;
  onOpen?: (asset: CleanupAsset) => void;
  onClick?: (asset: CleanupAsset) => void;
  overlay?: (asset: CleanupAsset) => JSX.Element;
}) {
  let root!: HTMLDivElement;
  const [width, setWidth] = createSignal(0);
  const byId = createMemo(() => new Map(props.assets.map((asset) => [asset.id, asset])));
  const tiles = createMemo(() => props.assets.map(toTile));
  const rowHeight = () => props.rowHeight ?? (width() < 640 ? 112 : 200);
  const gap = () => (width() < 640 ? 2 : 4);
  const layout = createMemo(() => (width() ? justify(tiles(), width(), rowHeight(), gap()) : { rows: [], height: 0 }));
  const placed = createMemo(() => {
    const out: PlacedTile[] = [];
    for (const row of layout().rows) for (const tile of row.tiles) out.push({ ...tile, top: row.top });
    return out;
  });
  const asset = (tile: TimelineAsset) => byId().get(tile.id)!;

  onSettled(() => {
    const observer = new ResizeObserver(([entry]) => setWidth(entry.contentRect.width));
    observer.observe(root);
    return () => observer.disconnect();
  });

  return (
    <div ref={root} class="relative w-full" style={{ height: `${layout().height}px` }}>
      <For each={placed()} keyed={(tile) => tile.asset.id}>
        {(tile) => (
          <Thumbnail
            tile={tile()}
            selection={props.selection}
            onOpen={props.onOpen && ((item) => props.onOpen!(asset(item)))}
            onClick={props.onClick && ((item) => props.onClick!(asset(item)))}
            overlay={props.overlay && ((item) => props.overlay!(asset(item)))}
          />
        )}
      </For>
    </div>
  );
}
