import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconBlur from "~icons/tabler/blur";
import IconBursts from "~icons/tabler/box-multiple";
import IconCopy from "~icons/tabler/copy";
import IconSpace from "~icons/tabler/database";
import IconPlay from "~icons/tabler/player-play";
import IconScreenshot from "~icons/tabler/screenshot";

import Calendar from "../cleanup/Calendar";
import { createConfirm } from "../cleanup/actions";
import {
  browserTimeZone,
  type Calendar as CalendarData,
  cleanup,
  type CleanupAsset,
  type CountQueue,
  dominantCity,
  monthDayLabel,
  plural,
  type QueueCount,
  QUEUE_TITLES,
  todayMonthDay,
} from "../cleanup/api";
import { toast } from "../components/Toast";
import { getFeatures } from "../queries";
import { formatBytes } from "../sharing/api";
import { mediaUrl, assets as assetApi } from "../viewer/api";

const QUEUES: CountQueue[] = ["space_hogs", "bursts", "screenshots", "duplicates", "blurry"];
const ICONS = {
  space_hogs: IconSpace,
  bursts: IconBursts,
  screenshots: IconScreenshot,
  duplicates: IconCopy,
  blurry: IconBlur,
};
const HREFS: Record<CountQueue, string> = {
  space_hogs: "/utilities/cleanup/space-hogs",
  bursts: "/utilities/cleanup/bursts",
  screenshots: "/utilities/cleanup/screenshots",
  duplicates: "/utilities/duplicates",
  blurry: "/utilities/cleanup/blurry",
};
// the queues whose first photo covers their card, bursts is the heaviest to group so it keeps its icon.
const COVERS: Partial<Record<CountQueue, "space_hogs" | "screenshots" | "blurry">> = {
  space_hogs: "space_hogs",
  screenshots: "screenshots",
  blurry: "blurry",
};
const PEEK_DELAY = 150;
const PEEK_THUMBNAILS = 5;
// how long a photo takes to decide, for the banner's estimate.
const SECONDS_PER_PHOTO = 4;

type Peek = {
  monthDay: number;
  photos: number;
  years: number;
  busiest?: { year: number; city: string | null };
  assets: CleanupAsset[];
};

const countLabel = (queue: CountQueue, count: QueueCount) => {
  if (queue === "space_hogs") return plural(count.count, "file", "files");
  if (queue === "bursts") return `up to ${count.count.toLocaleString()}`;
  if (queue === "duplicates") return plural(count.count, "group", "groups");
  if (count.analysedPercent !== void 0 && count.analysedPercent < 100) return `${count.count.toLocaleString()} so far`;
  return count.count.toLocaleString();
};

export default function Cleanup() {
  const navigate = useNavigate();
  const features = createMemo(() => getFeatures());
  const trashEnabled = () => features()?.trash !== false;
  const today = todayMonthDay();
  const { ask, Confirm } = createConfirm();
  const [calendar, setCalendar] = createSignal<CalendarData>();
  const [trash, setTrash] = createSignal<{ count: number; bytes: number }>();
  const [counts, setCounts] = createSignal<Partial<Record<CountQueue, QueueCount>>>({});
  const [covers, setCovers] = createSignal<Partial<Record<CountQueue, CleanupAsset>>>({});
  const [settled, setSettled] = createSignal(0);
  const [peekDay, setPeekDay] = createSignal(today);
  const [peek, setPeek] = createSignal<Peek>();
  const cache = new Map<number, Peek>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let controller: AbortController | undefined;

  const couldFree = createMemo(() =>
    settled() < QUEUES.length ? void 0 : Object.values(counts()).reduce((sum, count) => sum + count.bytes, 0),
  );
  const peekShown = createMemo(() => (peek()?.monthDay === peekDay() ? peek() : void 0));
  const peekReviewed = createMemo(() => {
    const day = calendar()?.days.find((d) => d.monthDay === peekDay());
    return !!day?.reviewedAt && day.assetCount > 0;
  });

  const loadCount = async (queue: CountQueue) => {
    try {
      const count = await cleanup.count(queue);
      setCounts((all) => ({ ...all, [queue]: count }));
      const cover = COVERS[queue];
      if (count.count > 0 && cover) {
        const page = await cleanup.page(cover, { limit: 1 }).catch(() => void 0);
        const first = page?.items[0];
        if (first) setCovers((all) => ({ ...all, [queue]: first }));
      }
    } catch (error) {
      toast(`Failed to load assets: ${(error as Error).message}`);
    } finally {
      setSettled((n) => n + 1);
    }
  };

  const loadTrash = () =>
    cleanup.trash().then(setTrash, (error: Error) => toast(`Failed to load assets: ${error.message}`));

  const loadPeek = async (monthDay: number, signal: AbortSignal) => {
    const { years } = await cleanup.years(monthDay);
    if (signal.aborted) return;
    const photos = years.reduce((sum, year) => sum + year.count, 0);
    // the year with the most photos, the most recent on a tie.
    const busiest = years.reduce<(typeof years)[number] | undefined>(
      (best, year) =>
        !best || year.count > best.count || (year.count === best.count && year.year > best.year) ? year : best,
      void 0,
    );
    const assets = busiest ? (await cleanup.day(monthDay, busiest.year)).assets : [];
    if (signal.aborted) return;
    const result: Peek = {
      monthDay,
      photos,
      years: years.length,
      busiest: busiest && { year: busiest.year, city: dominantCity(assets) },
      assets: assets.slice(0, PEEK_THUMBNAILS),
    };
    cache.set(monthDay, result);
    setPeek(result);
  };

  const startPeek = (monthDay: number, delay: number) => {
    setPeekDay(monthDay);
    clearTimeout(timer);
    controller?.abort();
    const cached = cache.get(monthDay);
    if (cached) {
      setPeek(cached);
      return;
    }
    timer = setTimeout(() => {
      const current = new AbortController();
      controller = current;
      loadPeek(monthDay, current.signal).catch((error: Error) => {
        if (!current.signal.aborted) toast(`Failed to load assets: ${error.message}`);
      });
    }, delay);
  };

  const emptyTrash = async () => {
    const ok = await ask({
      title: "Empty trash",
      text: "Are you sure you want to empty the trash? This will remove all the assets in trash permanently from Imora. You cannot undo this action!",
      confirm: "Empty",
    });
    if (!ok) return;
    try {
      const { count } = await assetApi.emptyTrash();
      toast(`Permanently deleted ${plural(count, "asset", "assets")}`);
      await loadTrash();
    } catch (error) {
      toast((error as Error).message);
    }
  };

  onSettled(() => {
    cleanup
      .calendar(browserTimeZone())
      .then(setCalendar, (error: Error) => toast(`Failed to load assets: ${error.message}`));
    if (trashEnabled()) void loadTrash();
    for (const queue of QUEUES) void loadCount(queue);
    startPeek(today, 0);
    return () => {
      clearTimeout(timer);
      controller?.abort();
    };
  });

  const peekDate = () => (peekDay() === today ? `Today · ${monthDayLabel(today)}` : monthDayLabel(peekDay()));
  const minutes = () => Math.round(((peekShown()?.photos ?? 0) * SECONDS_PER_PHOTO) / 60);

  return (
    <>
      <Title>Cleanup · Imora</Title>
      <div class="mx-auto max-w-6xl px-4 py-6 sm:px-8">
        <header class="mb-6 flex flex-wrap items-end gap-3">
          <div class="min-w-0">
            <p class="text-[13px] muted">
              <a href="/utilities" class="hover:underline">
                Utilities
              </a>{" "}
              / Cleanup
            </p>
            <h1 class="display mt-1 text-3xl">Cleanup</h1>
            <Show when={calendar()}>
              {(data) => (
                <p class="mt-1 text-[13px] tabular-nums muted">
                  {data().daysReviewed} of 366 days reviewed · {data().streak}-day streak
                </p>
              )}
            </Show>
          </div>
          <div class="ml-auto">
            <Show
              when={couldFree() !== void 0}
              fallback={<span class="inline-block h-7 w-40 animate-pulse rounded-full bg-well dark:bg-panel-raised" />}
            >
              <span class="inline-flex items-center whitespace-nowrap rounded-full border border-green-500/30 bg-green-500/10 px-3 py-1 text-xs font-medium tabular-nums text-green-700 dark:text-green-400">
                Could still free {formatBytes(couldFree()!)}
              </span>
            </Show>
          </div>
        </header>

        <section class="surface grid items-center gap-5 overflow-hidden p-4 md:grid-cols-[1.1fr_1fr] md:p-5">
          <Show
            when={peekShown()}
            fallback={<div class="h-44 animate-pulse rounded-2xl bg-well md:h-52 dark:bg-panel-raised" />}
          >
            {(current) => (
              <div class="grid h-44 grid-cols-[2fr_1fr_1fr] grid-rows-2 gap-1.5 md:h-52">
                <For each={current().assets} keyed={(asset) => asset.id}>
                  {(asset, index) => (
                    <img
                      src={mediaUrl(asset().id, index() === 0 ? "preview" : "thumbnail", undefined, asset().thumbhash)}
                      alt={asset().originalFileName}
                      draggable={false}
                      class={[
                        "size-full rounded-xl bg-well object-cover dark:bg-panel-raised",
                        index() === 0 && "row-span-2 rounded-2xl",
                      ]}
                    />
                  )}
                </For>
                <Show when={!current().assets.length}>
                  <div class="col-span-3 row-span-2 rounded-2xl bg-well dark:bg-panel-raised" />
                </Show>
              </div>
            )}
          </Show>
          <div class="min-w-0">
            <p class="text-xs font-semibold uppercase tracking-widest muted">{peekDate()}</p>
            <Show
              when={peekShown()}
              fallback={
                <>
                  <div class="my-3 h-8 w-64 animate-pulse rounded-lg bg-well dark:bg-panel-raised" />
                  <div class="mb-4 h-4 w-48 animate-pulse rounded bg-well dark:bg-panel-raised" />
                </>
              }
            >
              {(current) => (
                <Show
                  when={current().photos > 0}
                  fallback={<p class="display my-2 text-2xl">No photos were taken on this date.</p>}
                >
                  <p class="display my-1.5 text-3xl tabular-nums">
                    {plural(current().photos, "photo", "photos")} from {plural(current().years, "year", "years")}
                  </p>
                  <p class="mb-4 text-sm muted">
                    {peekReviewed()
                      ? "Reviewed. You can open it again any time. "
                      : minutes() >= 1
                        ? `About ${plural(minutes(), "minute", "minutes")}. `
                        : ""}
                    <Show when={current().busiest}>
                      {(busiest) =>
                        busiest().city
                          ? `${busiest().year} in ${busiest().city} has the most.`
                          : `${busiest().year} has the most.`
                      }
                    </Show>
                  </p>
                </Show>
              )}
            </Show>
            <button
              class="btn-primary"
              disabled={!peekShown()?.photos}
              onClick={() => navigate(`/utilities/cleanup/rewind/${peekDay()}`)}
            >
              <IconPlay class="size-4" />
              {peekDay() === today ? "Start today's rewind" : "Rewind this day"}
            </button>
          </div>
        </section>

        <section class="mt-7">
          <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
            <h2 class="display text-lg">Quick wins</h2>
            <Show when={trashEnabled()}>
              <div class="flex items-center gap-2 text-[13px] tabular-nums muted">
                <Show when={trash()} fallback={<span class="inline-block h-3 w-24 animate-pulse rounded bg-well" />}>
                  Trash: {formatBytes(trash()!.bytes)}
                </Show>
                <button class="btn-danger" disabled={!trash()?.count} onClick={() => void emptyTrash()}>
                  Empty
                </button>
              </div>
            </Show>
          </div>
          <div class="grid grid-cols-2 gap-2.5 sm:grid-cols-3 lg:grid-cols-5">
            <For each={QUEUES}>
              {(queue) => {
                const Icon = ICONS[queue];
                const count = () => counts()[queue];
                const cover = () => covers()[queue];
                return (
                  <a
                    href={HREFS[queue]}
                    class="surface group flex min-h-40 flex-col overflow-hidden transition hover:-translate-y-0.5 hover:shadow-lg"
                  >
                    <div class="relative h-20 bg-well dark:bg-panel-raised">
                      <Show
                        when={cover()}
                        fallback={
                          <div class="grid size-full place-items-center">
                            <Icon class="size-8 text-grape dark:text-wisteria" />
                          </div>
                        }
                      >
                        {(asset) => (
                          <img
                            src={mediaUrl(asset().id, "thumbnail", undefined, asset().thumbhash)}
                            alt=""
                            draggable={false}
                            class="size-full object-cover"
                          />
                        )}
                      </Show>
                    </div>
                    <div class="flex flex-1 flex-col gap-0.5 p-3">
                      <p class="text-[14px] font-semibold">{QUEUE_TITLES[queue]}</p>
                      <Show
                        when={count()}
                        fallback={<span class="mt-1 inline-block h-3 w-16 animate-pulse rounded bg-well" />}
                      >
                        {(value) => (
                          <>
                            <p class="text-[13px] tabular-nums muted">
                              {value().count ? countLabel(queue, value()) : "All clear"}
                            </p>
                            <Show when={value().bytes > 0}>
                              <p class="text-[13px] font-medium tabular-nums text-grape dark:text-wisteria">
                                {formatBytes(value().bytes)}
                              </p>
                            </Show>
                            <Show when={value().analysedPercent !== void 0 && value().analysedPercent! < 100}>
                              <p class="text-[12px] faint">Analysing... {value().analysedPercent}% of library</p>
                            </Show>
                          </>
                        )}
                      </Show>
                    </div>
                  </a>
                );
              }}
            </For>
          </div>
        </section>

        <section class="surface mt-7 p-4 md:p-5">
          <Show
            when={calendar()}
            fallback={<div class="h-40 w-full animate-pulse rounded-lg bg-well dark:bg-panel-raised" />}
          >
            {(data) => (
              <Calendar
                days={data().days}
                today={today}
                onPeek={(monthDay) => {
                  if (monthDay !== peekDay()) startPeek(monthDay, PEEK_DELAY);
                }}
                onLeave={() => {
                  if (peekDay() !== today) startPeek(today, 0);
                }}
                onOpen={(monthDay) => navigate(`/utilities/cleanup/rewind/${monthDay}`)}
              />
            )}
          </Show>
        </section>
      </div>
      <Confirm />
    </>
  );
}
