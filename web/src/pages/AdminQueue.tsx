import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import { createMemo, For, onSettled, Show } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconClock from "~icons/tabler/clock";
import IconPlayerPause from "~icons/tabler/player-pause";
import IconPlayerPlay from "~icons/tabler/player-play";
import IconTrash from "~icons/tabler/trash";
import IconX from "~icons/tabler/x";

import { type QueueName, queues as api } from "../admin/api";
import {
  latestQueues,
  listenQueues,
  QUEUE_INFO,
  queueFromSlug,
  queueSnapshots,
  queueTitle,
  refreshQueues,
} from "../admin/queues";
import { errorMessage } from "../admin/UserDialogs";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";

const SERIES = [
  {
    key: "failed",
    label: "Failed",
    color: "stroke-danger dark:stroke-danger-dark",
    dot: "bg-danger dark:bg-danger-dark",
  },
  { key: "active", label: "Active", color: "stroke-grape dark:stroke-wisteria", dot: "bg-grape dark:bg-wisteria" },
  { key: "waiting", label: "Waiting", color: "stroke-steel dark:stroke-silver", dot: "bg-steel dark:bg-silver" },
] as const;

/** gallery's `QueueGraph`: failed, active and waiting counts over the last polls. */
function QueueGraph(props: { name: QueueName }) {
  const width = 800;
  const height = 260;
  const pad = { top: 12, right: 12, bottom: 28, left: 44 };

  const points = createMemo(() =>
    queueSnapshots().map(({ at, queues }) => {
      const stats = queues?.find((q) => q.name === props.name)?.statistics;
      return {
        at,
        failed: stats ? stats.failed : null,
        active: stats ? stats.active : null,
        waiting: stats ? stats.waiting + stats.paused : null,
      };
    }),
  );

  const range = createMemo(() => {
    const list = points();
    const start = list[0]?.at ?? Date.now();
    const end = Math.max(start + 1, (list.at(-1)?.at ?? start) + 5000);
    const top = Math.max(1, ...list.flatMap((p) => [p.failed ?? 0, p.active ?? 0, p.waiting ?? 0]));
    return { start, end, top: Math.ceil(top * 1.1) };
  });

  const x = (at: number) =>
    pad.left + ((at - range().start) / (range().end - range().start)) * (width - pad.left - pad.right);
  const y = (value: number) => pad.top + (1 - value / range().top) * (height - pad.top - pad.bottom);

  const path = (key: "failed" | "active" | "waiting") => {
    let d = "";
    let pen = false;
    for (const point of points()) {
      const value = point[key];
      if (value === null) {
        pen = false;
        continue;
      }
      d += `${pen ? "L" : "M"}${x(point.at).toFixed(1)},${y(value).toFixed(1)}`;
      pen = true;
    }
    // held to the right edge like gallery's last point, five seconds ahead.
    const last = points().findLast((p) => p[key] !== null);
    if (last) d += `L${x(range().end).toFixed(1)},${y(last[key]!).toFixed(1)}`;
    return d;
  };

  const ticks = createMemo(() => [0, 0.5, 1].map((share) => Math.round(range().top * share)));
  const time = (at: number) =>
    new Date(at).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit" });

  return (
    <div>
      <svg viewBox={`0 0 ${width} ${height}`} class="h-auto w-full" role="img" aria-label="Jobs over time">
        <For each={ticks()}>
          {(tick) => (
            <>
              <line
                x1={pad.left}
                x2={width - pad.right}
                y1={y(tick)}
                y2={y(tick)}
                class="stroke-hairline dark:stroke-hairline-dark"
                vector-effect="non-scaling-stroke"
              />
              <text x={pad.left - 8} y={y(tick) + 4} text-anchor="end" class="fill-steel text-[11px] dark:fill-silver">
                {tick}
              </text>
            </>
          )}
        </For>
        <Show when={points().length}>
          <text x={pad.left} y={height - 8} class="fill-steel text-[11px] dark:fill-silver">
            {time(range().start)}
          </text>
          <text x={width - pad.right} y={height - 8} text-anchor="end" class="fill-steel text-[11px] dark:fill-silver">
            {time(range().end)}
          </text>
        </Show>
        <For each={SERIES}>
          {(series) => (
            <path
              d={path(series.key)}
              fill="none"
              stroke-width="2"
              vector-effect="non-scaling-stroke"
              class={series.color}
            />
          )}
        </For>
      </svg>
      <div class="mt-2 flex gap-4 text-[13px] muted">
        <For each={SERIES}>
          {(series) => (
            <span class="flex items-center gap-1.5">
              <span class={["size-2.5 rounded-full", series.dot]} />
              {series.label}
            </span>
          )}
        </For>
      </div>
    </div>
  );
}

export default function AdminQueue() {
  const params = useParams<{ name: string }>();
  const navigate = useNavigate();
  const name = () => queueFromSlug(params.name);
  const queue = createMemo(() => latestQueues()?.find((q) => q.name === name()));

  onSettled(() => {
    if (!QUEUE_INFO[name()]) {
      navigate("/admin/queues", { replace: true });
      return;
    }
    return listenQueues();
  });

  const act = async (work: () => Promise<unknown>, done?: string) => {
    try {
      await work();
      await refreshQueues();
      if (done) toast(done);
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  return (
    <>
      <Title>{queueTitle(name())} · Job queues · Imora</Title>
      <div class="flex flex-col gap-6">
        <a href="/admin/queues" class="btn-quiet self-start -ml-3.5">
          <IconArrowLeft class="size-4.5" />
          Job queues
        </a>
        <Show
          when={queue()}
          fallback={
            <div class="grid h-40 place-items-center">
              <Spinner />
            </div>
          }
        >
          {(q) => (
            <>
              <div class="flex flex-wrap items-start justify-between gap-4">
                <div>
                  <h1 class="display flex flex-wrap items-center gap-3 text-4xl">
                    {queueTitle(q().name)}
                    <Show when={q().isPaused}>
                      <span class="chip bg-amber-500/15 text-amber-700 dark:text-amber-300">Paused</span>
                    </Show>
                  </h1>
                  <Show when={QUEUE_INFO[q().name]?.description}>
                    <p class="mt-2 max-w-2xl text-[15px] muted">{QUEUE_INFO[q().name]?.description}</p>
                  </Show>
                </div>
                <div class="flex flex-wrap gap-1">
                  <Show
                    when={q().isPaused}
                    fallback={
                      <button class="btn-quiet" onClick={() => act(() => api.update(q().name, true))}>
                        <IconPlayerPause class="size-4.5" />
                        Pause
                      </button>
                    }
                  >
                    <button class="btn-quiet" onClick={() => act(() => api.update(q().name, false))}>
                      <IconPlayerPlay class="size-4.5" />
                      Resume
                    </button>
                  </Show>
                  <button
                    class="btn-quiet"
                    onClick={() => act(() => api.empty(q().name, false), `Cleared jobs for: ${queueTitle(q().name)}`)}
                  >
                    <IconX class="size-4.5" />
                    Clear
                  </button>
                  <button
                    class="btn-danger"
                    onClick={() => act(() => api.empty(q().name, true), "Removed failed jobs")}
                  >
                    <IconTrash class="size-4.5" />
                    Remove failed jobs
                  </button>
                </div>
              </div>

              <div class="flex flex-wrap gap-2">
                <span class="chip">Active: {q().statistics.active.toLocaleString()}</span>
                <span class="chip">Waiting: {(q().statistics.waiting + q().statistics.paused).toLocaleString()}</span>
                <Show when={q().statistics.failed > 0}>
                  <span class="chip bg-danger/12 text-danger dark:(bg-danger-dark/15 text-danger-dark)">
                    Failed: {q().statistics.failed.toLocaleString()}
                  </span>
                </Show>
              </div>

              <section class="surface flex flex-col gap-4 px-6 py-5">
                <h2 class="flex items-center gap-2.5 text-[15px] font-semibold text-grape dark:text-wisteria">
                  <IconClock class="size-5" />
                  Jobs over time
                </h2>
                <QueueGraph name={q().name} />
              </section>
            </>
          )}
        </Show>
      </div>
    </>
  );
}
