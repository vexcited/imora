// positions for the whole timeline: month sections stacked vertically, each
// holding day groups of justified rows. unloaded months get an estimated height.

import type { Bucket, TimelineAsset } from "./api";

export type Metrics = {
  width: number;
  rowHeight: number;
  gap: number;
  monthHeader: number;
  dayHeader: number;
  sectionGap: number;
};

export type Tile = { asset: TimelineAsset; left: number; top: number; width: number; height: number };
export type Row = { top: number; height: number; tiles: Tile[] };
export type Day = { key: string; date: Date; top: number; rows: Row[] };
export type Section = {
  bucket: Bucket;
  date: Date;
  top: number;
  height: number;
  loaded: boolean;
  days: Day[];
};

// very wide panoramas and tall screenshots would otherwise dominate a row.
const clampRatio = (ratio: number) => Math.min(Math.max(ratio, 0.4), 3);

/** splits `assets` into rows filling `width`, each row scaled to the height closest to `rowHeight`. */
export function justify(assets: TimelineAsset[], width: number, rowHeight: number, gap: number) {
  const rows: Row[] = [];
  let top = 0;
  let start = 0;

  while (start < assets.length) {
    let end = start;
    let ratios = 0;
    let best = { end: start + 1, height: rowHeight };

    while (end < assets.length) {
      ratios += clampRatio(assets[end].ratio);
      end++;
      const height = (width - gap * (end - start - 1)) / ratios;
      best = { end, height };
      if (height <= rowHeight) {
        // keep the previous break when it lands closer to the target height.
        const previous =
          end - start > 1 ? (width - gap * (end - start - 2)) / (ratios - clampRatio(assets[end - 1].ratio)) : Infinity;
        if (previous - rowHeight < rowHeight - height) best = { end: end - 1, height: previous };
        break;
      }
    }

    // the last row keeps the target height instead of stretching to the edge.
    const last = best.end >= assets.length && best.height > rowHeight;
    const height = Math.round(last ? rowHeight : best.height);
    const tiles: Tile[] = [];
    let left = 0;
    for (let i = start; i < best.end; i++) {
      const tileWidth = Math.round(clampRatio(assets[i].ratio) * height);
      tiles.push({ asset: assets[i], left, top, width: tileWidth, height });
      left += tileWidth + gap;
    }
    // absorb rounding so full rows end exactly at the right edge.
    if (!last && tiles.length) tiles[tiles.length - 1].width += width - (left - gap);

    rows.push({ top, height, tiles });
    top += height + gap;
    start = best.end;
  }

  return { rows, height: Math.max(0, top - gap) };
}

const dayKey = (date: Date) => date.toISOString().slice(0, 10);

function layoutDays(assets: TimelineAsset[], metrics: Metrics) {
  const groups = new Map<string, TimelineAsset[]>();
  for (const asset of assets) {
    const key = dayKey(asset.local);
    groups.set(key, [...(groups.get(key) ?? []), asset]);
  }

  const days: Day[] = [];
  let top = metrics.monthHeader;
  for (const [key, group] of groups) {
    const { rows, height } = justify(group, metrics.width, metrics.rowHeight, metrics.gap);
    days.push({
      key,
      date: new Date(`${key}T00:00:00Z`),
      top,
      rows: rows.map((row) => ({ ...row, top: row.top + metrics.dayHeader })),
    });
    top += metrics.dayHeader + height + metrics.sectionGap;
  }
  return { days, height: top };
}

/** gallery's height for a month that is not loaded yet, rows of 1.5 ratio tiles at 70% density. */
function estimate(count: number, metrics: Metrics) {
  const unwrappedWidth = 1.5 * count * metrics.rowHeight * 0.7;
  const rows = Math.ceil(unwrappedWidth / Math.max(1, metrics.width));
  return metrics.monthHeader + Math.max(1, rows) * metrics.rowHeight;
}

export function layoutTimeline(buckets: Bucket[], loaded: Map<string, TimelineAsset[]>, metrics: Metrics) {
  const sections: Section[] = [];
  let top = 0;
  for (const bucket of buckets) {
    const assets = loaded.get(bucket.timeBucket);
    const { days, height } = assets
      ? layoutDays(assets, metrics)
      : { days: [], height: estimate(bucket.count, metrics) };
    sections.push({
      bucket,
      date: new Date(`${bucket.timeBucket}T00:00:00Z`),
      top,
      height,
      loaded: !!assets,
      days,
    });
    top += height;
  }
  return { sections, height: top };
}

/** the index of the section containing `y`, by binary search. */
export function sectionAt(sections: Section[], y: number) {
  let low = 0;
  let high = sections.length - 1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (sections[middle].top <= y) low = middle;
    else high = middle - 1;
  }
  return low;
}
