// a big number with its label and icon, gallery's `ServerStatisticsCard`.

import type { JSX } from "@solidjs/web";
import { Show } from "solid-js";

export default function StatCard(props: { icon: JSX.Element; title: string; value?: string; unit?: string }) {
  return (
    <div class="surface flex flex-1 flex-col gap-3 px-6 py-5">
      <div class="flex items-center gap-2.5 text-grape dark:text-wisteria">
        {props.icon}
        <span class="text-[15px] font-semibold">{props.title}</span>
      </div>
      <p class="display text-4xl tabular-nums">
        <Show
          when={props.value !== undefined}
          fallback={<span class="inline-block h-9 w-24 animate-pulse rounded-lg bg-black/6 dark:bg-white/8" />}
        >
          {props.value}
          <Show when={props.unit}>
            <span class="ml-1.5 text-lg font-medium muted">{props.unit}</span>
          </Show>
        </Show>
      </p>
    </div>
  );
}

/** gallery's `getBytesWithUnit`: binary units, `precision` decimals at most. */
export function bytesWithUnit(bytes: number, precision = 1): [string, string] {
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return [String(+value.toFixed(precision)), units[unit]];
}
