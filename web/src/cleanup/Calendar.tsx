import { createMemo, For, Repeat } from "solid-js";

import { type CalendarDay, monthDayLabel, plural, shadeLevel, shadeScale } from "./api";

const MONTHS = Array.from({ length: 12 }, (_, i) => ({
  month: i + 1,
  days: new Date(2000, i + 1, 0).getDate(),
}));

const SHADES = [
  "bg-black/6 dark:bg-white/8",
  "bg-amethyst/30",
  "bg-amethyst/50",
  "bg-amethyst/75",
  "bg-grape dark:bg-wisteria",
];

const monthName = (month: number) => new Date(2000, month - 1, 1).toLocaleDateString(undefined, { month: "short" });

/** the year as twelve rows of days, shaded by how many photos each date holds across all years. */
export default function Calendar(props: {
  days: CalendarDay[];
  today: number;
  onPeek: (monthDay: number) => void;
  onLeave: () => void;
  onOpen: (monthDay: number) => void;
}) {
  const byDay = createMemo(() => new Map(props.days.map((day) => [day.monthDay, day])));
  const scale = createMemo(() => shadeScale(props.days.map((day) => day.assetCount)));

  const cell = (monthDay: number) => {
    const day = byDay().get(monthDay);
    if (day?.reviewedAt && day.assetCount > 0) {
      return shadeLevel(day.assetCount, scale()) <= 1 ? "bg-green-500/55" : "bg-green-500";
    }
    return SHADES[shadeLevel(day?.assetCount ?? 0, scale())];
  };

  const label = (monthDay: number) => {
    const day = byDay().get(monthDay);
    const count = plural(day?.assetCount ?? 0, "photo", "photos");
    const reviewed = day?.reviewedAt && day.assetCount > 0 ? ", reviewed" : "";
    return `${monthDayLabel(monthDay)}: ${count}${reviewed}`;
  };

  return (
    <div>
      <div
        class="-m-1 overflow-x-auto p-1"
        role="group"
        aria-label="Your year"
        onPointerLeave={() => props.onLeave()}
        onFocusOut={(event) => {
          if (!(event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))) {
            props.onLeave();
          }
        }}
      >
        <div class="grid min-w-[42rem] gap-1">
          <For each={MONTHS}>
            {(month) => (
              <div class="flex items-center gap-2">
                <span class="w-9 shrink-0 text-[12px] font-medium muted">{monthName(month.month)}</span>
                <div class="grid flex-1 grid-cols-[repeat(31,minmax(0,1fr))] gap-[3px]">
                  <Repeat count={month.days}>
                    {(index) => {
                      const monthDay = month.month * 100 + index + 1;
                      return (
                        <button
                          class={[
                            "aspect-square min-w-0 cursor-pointer rounded-[3px] transition-transform hover:scale-125 focus-visible:(outline-none ring-2 ring-amethyst)",
                            cell(monthDay),
                            monthDay === props.today && "ring-2 ring-ink dark:ring-snow",
                          ]}
                          aria-label={label(monthDay)}
                          title={label(monthDay)}
                          onPointerEnter={() => props.onPeek(monthDay)}
                          onFocus={() => props.onPeek(monthDay)}
                          onClick={() => props.onOpen(monthDay)}
                        />
                      );
                    }}
                  </Repeat>
                </div>
              </div>
            )}
          </For>
        </div>
      </div>
      <div class="mt-4 flex flex-wrap items-center gap-x-5 gap-y-2 text-[12px] muted">
        <span class="flex items-center gap-1.5">
          <span class="size-3 rounded-[3px] bg-black/6 dark:bg-white/8" />
          No photos
        </span>
        <span class="flex items-center gap-1.5">
          <span class="size-3 rounded-[3px] bg-amethyst/50" />
          Photos to review
        </span>
        <span class="flex items-center gap-1.5">
          <span class="size-3 rounded-[3px] bg-green-500" />
          Reviewed
        </span>
        <span class="flex items-center gap-1.5">
          <span class="size-3 rounded-[3px] ring-2 ring-ink dark:ring-snow" />
          Today
        </span>
      </div>
    </div>
  );
}
