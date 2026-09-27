// a year of daily counts as a github style grid, weeks as columns starting on sunday, like
// gallery's `CalendarHeatmap`.

import { createMemo, For } from "solid-js";

import type { CalendarHeatmap as Data } from "../admin/api";

const LEVELS = [
  "bg-black/6 dark:bg-white/8",
  "bg-amethyst/30",
  "bg-amethyst/50",
  "bg-amethyst/75",
  "bg-grape dark:bg-wisteria",
];

export default function CalendarHeatmap(props: {
  data: Data;
  itemLabel: (date: string, count: number) => string;
  totalLabel: (count: number) => string;
}) {
  const max = createMemo(() => Math.max(0, ...props.data.series.map((day) => day.count)));
  // the first day sits on its weekday row, gallery's padding.
  const padding = createMemo(() => new Date(`${props.data.from}T00:00:00Z`).getUTCDay());

  const level = (count: number) => {
    const top = max();
    if (count === 0 || top === 0) return LEVELS[0];
    if (count <= Math.ceil(top * 0.25)) return LEVELS[1];
    if (count <= Math.ceil(top * 0.5)) return LEVELS[2];
    if (count <= Math.ceil(top * 0.75)) return LEVELS[3];
    return LEVELS[4];
  };

  const label = (date: string) =>
    new Date(`${date}T00:00:00Z`).toLocaleDateString(undefined, { month: "short", day: "numeric", timeZone: "UTC" });
  const weekday = (index: number) =>
    new Date(Date.UTC(2023, 0, 1 + index)).toLocaleDateString(undefined, { weekday: "short", timeZone: "UTC" });

  return (
    <div class="w-full">
      <div class="flex gap-1.5 overflow-x-auto pb-1">
        <div class="grid shrink-0 grid-rows-7 gap-0.5 text-[10px] leading-none muted">
          <For each={[0, 1, 2, 3, 4, 5, 6]}>
            {(day) => <span class="flex h-3 items-center">{day % 2 === 1 ? weekday(day) : ""}</span>}
          </For>
        </div>
        <div class="grid grid-flow-col grid-rows-7 gap-0.5">
          <For each={props.data.series}>
            {(day, index) => (
              <div
                class={["size-3 rounded-[3px]", level(day.count)]}
                style={index() === 0 ? { "grid-row-start": padding() + 1 } : undefined}
                title={props.itemLabel(label(day.date), day.count)}
                aria-label={props.itemLabel(label(day.date), day.count)}
              />
            )}
          </For>
        </div>
      </div>
      <div class="mt-2 flex flex-wrap items-center gap-1.5 text-[12px] muted">
        <span>Less</span>
        <For each={LEVELS}>{(color) => <span class={["size-3 rounded-[3px]", color]} />}</For>
        <span>More</span>
        <span class="ml-4">{props.totalLabel(props.data.totalCount)}</span>
      </div>
    </div>
  );
}
