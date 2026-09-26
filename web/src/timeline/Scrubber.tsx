// the date scrubber, following gallery's `Scrubber.svelte`: month segments are sized
// once from the timeline heights and only rebuilt when the width changes, the
// position comes from the month at the top of the viewport and how far into it
// the viewport is, so months loading while scrolling never move anything.

import { createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";

export type ScrubberMonth = { key: string; title: string; year: number; height: number };

/** where the viewport is: a month and a percentage of it, or an overall percentage. */
export type ScrubberPosition = { month?: string; monthPercent: number; overallPercent: number };

type Props = {
  months: ScrubberMonth[];
  /** the timeline height the month heights were measured against. */
  timelineHeight: number;
  height: number;
  position: ScrubberPosition;
  scrolling: boolean;
  coarse: boolean;
  onScrub: (position: ScrubberPosition) => void;
};

type Segment = ScrubberMonth & { top: number; hasLabel: boolean; hasDot: boolean };

const MOBILE_WIDTH = 20;
const DESKTOP_WIDTH = 60;
const HOVER_DATE_HEIGHT = 31.75;
const MIN_YEAR_LABEL_DISTANCE = 16;
const MIN_DOT_DISTANCE = 8;

export const scrubberWidth = (coarse: boolean) => (coarse ? MOBILE_WIDTH : DESKTOP_WIDTH);

export default function Scrubber(props: Props) {
  let rail!: HTMLDivElement;
  const [hover, setHover] = createSignal(false);
  const [dragging, setDragging] = createSignal(false);
  const [hoverY, setHoverY] = createSignal(0);
  const [hoverLabel, setHoverLabel] = createSignal<string>();

  const paddingTop = () => (props.coarse ? 25 : HOVER_DATE_HEIGHT);
  const paddingBottom = () => (props.coarse ? 25 : 10);
  const track = () => Math.max(0, props.height - (paddingTop() + paddingBottom()));

  // labels are picked from the oldest month up, then shown newest first.
  const segments = createMemo(() => {
    let spanWithoutLabel = 0;
    let spanWithoutDot = 0;
    let previousLabeled: Segment | undefined;
    const result: Segment[] = [];
    for (const month of [...props.months].reverse()) {
      const segment: Segment = {
        ...month,
        top: 0,
        height: (month.height / Math.max(1, props.timelineHeight)) * track(),
        hasLabel: false,
        hasDot: false,
      };
      if (previousLabeled) {
        if (previousLabeled.year !== segment.year && spanWithoutLabel > MIN_YEAR_LABEL_DISTANCE) {
          spanWithoutLabel = 0;
          segment.hasLabel = true;
          previousLabeled = segment;
        }
        if (segment.height > 5 && spanWithoutDot > MIN_DOT_DISTANCE) {
          segment.hasDot = true;
          spanWithoutDot = 0;
        }
      } else {
        segment.hasDot = true;
        segment.hasLabel = true;
        previousLabeled = segment;
      }
      spanWithoutLabel += segment.height;
      spanWithoutDot += segment.height;
      result.push(segment);
    }
    result.reverse();
    let top = 0;
    for (const segment of result) {
      segment.top = top;
      top += segment.height;
    }
    return result;
  });

  const scrollY = createMemo(() => {
    const { month, monthPercent, overallPercent } = props.position;
    const segment = month ? segments().find((s) => s.key === month) : undefined;
    return segment ? segment.top + monthPercent * segment.height : overallPercent * track();
  });

  const scrollSegment = createMemo(() => segments().find((s) => scrollY() < s.top + s.height) ?? segments().at(-1));

  const handlePointer = (clientY: number, drag?: boolean) => {
    if (drag !== undefined) setDragging(drag);
    const rect = rail.getBoundingClientRect();
    const y = Math.min(Math.max(clientY - rect.top - paddingTop(), 0), track());
    setHoverY(y);

    const segment = segments().find((s) => y < s.top + s.height) ?? segments().at(-1);
    const onPaddingTop = clientY < rect.top + paddingTop();
    const onPaddingBottom = clientY > rect.bottom - paddingBottom() - 1;
    setHoverLabel(onPaddingTop ? segments().at(0)?.title : onPaddingBottom ? segments().at(-1)?.title : segment?.title);

    if (!dragging() || !segment) return;
    props.onScrub({
      month: segment.key,
      monthPercent: segment.height ? Math.min(1, (y - segment.top) / segment.height) : 0,
      overallPercent: track() ? y / track() : 0,
    });
  };

  onSettled(() => {
    const move = (event: PointerEvent) => (dragging() || hover()) && handlePointer(event.clientY);
    const up = (event: PointerEvent) => {
      if (!dragging()) return;
      setDragging(false);
      if (event.pointerType !== "mouse") setHover(false);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  });
  onCleanup(() => setDragging(false));

  const width = () => {
    if (dragging()) return "100vw";
    if (props.coarse) return props.scrolling || hover() ? `${MOBILE_WIDTH}px` : "0px";
    return `${DESKTOP_WIDTH}px`;
  };

  return (
    <div
      ref={rail}
      role="scrollbar"
      tabindex="0"
      aria-orientation="vertical"
      aria-label="Timeline"
      aria-valuetext={hoverLabel() ?? scrollSegment()?.title}
      aria-valuenow={Math.round(scrollY() + paddingTop())}
      aria-valuemin={0}
      aria-valuemax={Math.round(track())}
      class="absolute right-0 top-0 z-1 cursor-row-resize select-none"
      style={{
        width: width(),
        height: `${props.height}px`,
        "padding-top": `${paddingTop()}px`,
        "padding-bottom": `${paddingBottom()}px`,
        "touch-action": "none",
      }}
      onPointerEnter={() => setHover(true)}
      onPointerLeave={() => !dragging() && setHover(false)}
      onPointerDown={(event) => {
        event.preventDefault();
        setHover(true);
        handlePointer(event.clientY, true);
      }}
    >
      <Show when={!props.coarse && hoverLabel() && (hover() || dragging())}>
        <div
          class={[
            "pointer-events-none absolute right-0 z-1 min-w-20 max-w-64 truncate rounded-tl-md border-b-2 border-grape bg-card/85 p-1 text-sm font-medium shadow-[0_0_8px_rgba(0,0,0,0.25)] dark:(border-wisteria bg-panel-raised/85)",
            { "rounded-bl-md": !dragging() },
          ]}
          style={{ top: `${hoverY() + 2}px` }}
        >
          {hoverLabel()}
        </div>
      </Show>

      <Show when={props.coarse && (props.scrolling || hover() || dragging())}>
        <div
          class="absolute right-0 flex h-[50px] w-8 flex-col items-center justify-center rounded-l-full bg-grape pl-1 text-[9px] leading-[11px] text-white dark:bg-panel-raised"
          style={{ top: `${paddingTop() + scrollY() - 25}px` }}
        >
          <span>▲</span>
          <span>▼</span>
          <p class="pointer-events-none absolute right-9 w-max rounded-full bg-grape/90 px-4 py-2 text-sm font-semibold text-white dark:bg-panel-raised/95">
            {dragging() ? hoverLabel() : scrollSegment()?.title}
          </p>
        </div>
      </Show>

      <Show when={!props.coarse && !dragging()}>
        <div
          class="absolute right-0 h-0.5 w-10 bg-grape dark:bg-wisteria"
          style={{ top: `${scrollY() + paddingTop() - 2}px` }}
        >
          <Show when={props.scrolling && !hover() && scrollSegment()}>
            {(segment) => (
              <p class="pointer-events-none absolute bottom-0 right-0 z-1 min-w-20 max-w-64 truncate rounded-tl-md border-b-2 border-grape bg-card/90 p-1 text-sm font-medium shadow-[0_0_8px_rgba(0,0,0,0.25)] dark:(border-wisteria bg-panel-raised/90)">
                {segment().title}
              </p>
            )}
          </Show>
        </div>
      </Show>

      <For each={segments()} keyed={(segment) => segment.key}>
        {(segment) => (
          <div class="relative" style={{ height: `${segment().height}px` }}>
            <Show when={!props.coarse}>
              <Show when={segment().hasLabel}>
                <div class="absolute bottom-0 right-5 font-mono text-[13px] muted">{segment().year}</div>
              </Show>
              <Show when={segment().hasDot}>
                <div class="absolute bottom-0 right-3 size-1 rounded-full bg-graphite/40 dark:bg-steel" />
              </Show>
            </Show>
          </div>
        )}
      </For>
    </div>
  );
}
