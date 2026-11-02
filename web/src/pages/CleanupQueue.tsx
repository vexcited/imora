import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconCheck from "~icons/tabler/check";
import IconStack from "~icons/tabler/stack-2";
import IconTrash from "~icons/tabler/trash";
import IconZoom from "~icons/tabler/zoom-in";

import Grid from "../cleanup/Grid";
import { commitWithUndo, createConfirm, keep } from "../cleanup/actions";
import {
  type BlurReason,
  type BurstGroup,
  cleanup,
  type CleanupAsset,
  type ListQueue,
  plural,
  type QueueCount,
  type QueueOptions,
  type QueueSlug,
  QUEUE_TITLES,
  REASON_LABELS,
  SLUGS,
  SPACE_HOG_DEFAULT_MIN_SIZE,
  SPACE_HOG_MIN_SIZES,
  type Strictness,
  type TypeFilter,
} from "../cleanup/api";
import SelectionBar from "../components/SelectionBar";
import Spinner from "../components/Spinner";
import Toggle from "../components/Toggle";
import { toast } from "../components/Toast";
import { getFeatures, getMe } from "../queries";
import { formatBytes } from "../sharing/api";
import { createSelection } from "../timeline/selection";
import { mediaUrl, stacks } from "../viewer/api";
import Viewer from "../viewer/Viewer";

const REASONS: BlurReason[] = ["all", "blurry", "dark", "bright"];
const STRICTNESS: Strictness[] = ["lenient", "balanced", "strict"];
const TYPES: [TypeFilter, string][] = [
  ["all", "All"],
  ["image", "Photos"],
  ["video", "Videos"],
];

const formatDate = (localDateTime: string) =>
  new Date(localDateTime).toLocaleDateString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  });

function QueuePage(props: { slug: QueueSlug }) {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const user = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const trashEnabled = () => features()?.trash !== false;
  const { ask, Confirm } = createConfirm();
  const slug = untrack(() => props.slug);
  const queue: ListQueue = SLUGS[slug];
  const base = `/utilities/cleanup/${slug}`;

  const [items, setItems] = createSignal<CleanupAsset[]>([]);
  const [groups, setGroups] = createSignal<BurstGroup[]>([]);
  const [cursor, setCursor] = createSignal<string | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [count, setCount] = createSignal<QueueCount>();
  const [busy, setBusy] = createSignal(false);
  const [reason, setReason] = createSignal<BlurReason>("all");
  const [strictness, setStrictness] = createSignal<Strictness>("balanced");
  const [hideFaces, setHideFaces] = createSignal(true);
  const [type, setType] = createSignal<TypeFilter>("all");
  const [minSize, setMinSize] = createSignal(SPACE_HOG_DEFAULT_MIN_SIZE);
  // a burst photo's mark when the user changed it, else the server's suggestion decides.
  const [burstMarks, setBurstMarks] = createSignal(new Map<string, "keep" | "trash">());
  const [frames, setFrames] = createSignal(new Map<string, string>());
  const selected = createSelection();
  let generation = 0;

  const filters = (): QueueOptions => {
    if (queue === "blurry") return { strictness: strictness(), reason: reason(), hideFaces: hideFaces() };
    if (queue === "space_hogs") return { type: type(), minSize: minSize() };
    return {};
  };

  const loadCount = () =>
    cleanup.count(queue, filters()).then(setCount, (error: Error) => toast(`Failed to load assets: ${error.message}`));

  const load = async (reset: boolean) => {
    const run = reset ? ++generation : generation;
    setLoading(true);
    try {
      const page = await cleanup.page(queue, { ...filters(), ...(reset || !cursor() ? {} : { cursor: cursor()! }) });
      if (run !== generation) return;
      setItems((list) => (reset ? page.items : [...list, ...page.items]));
      setGroups((list) => (reset ? page.groups : [...list, ...page.groups]));
      setCursor(page.nextCursor);
    } catch (error) {
      toast(`Failed to load assets: ${(error as Error).message}`);
    } finally {
      if (run === generation) setLoading(false);
    }
  };

  const reload = () => {
    selected.clear();
    void load(true);
    void loadCount();
  };

  const removeLocally = (ids: string[]) => {
    const gone = new Set(ids);
    setItems((list) => list.filter((asset) => !gone.has(asset.id)));
    setGroups((list) =>
      list
        .map((group) => ({ ...group, assets: group.assets.filter((asset) => !gone.has(asset.id)) }))
        .filter((group) => group.assets.length >= 2),
    );
    selected.clear();
  };

  const trash = async (ids: string[]) => {
    if (!ids.length || busy()) return;
    setBusy(true);
    try {
      const outcome = await commitWithUndo({
        queue,
        trashIds: ids,
        trashEnabled: trashEnabled(),
        ask,
        onRemoved: removeLocally,
        onRestored: reload,
      });
      if (outcome) {
        removeLocally(outcome.skipped.map((skip) => skip.id));
        void loadCount();
      }
    } finally {
      setBusy(false);
    }
  };

  const keepIds = async (ids: string[]) => {
    if (!ids.length || busy()) return;
    setBusy(true);
    try {
      if (await keep(queue, ids, removeLocally)) {
        void loadCount();
        toast(`Kept ${plural(ids.length, "photo", "photos")}`, 5000, {
          label: "Undo",
          run: () => {
            cleanup.forget(queue, ids).then(reload, (error: Error) => toast(`Can't apply changes: ${error.message}`));
          },
        });
      }
    } finally {
      setBusy(false);
    }
  };

  const burstMark = (group: BurstGroup, id: string) =>
    burstMarks().get(id) ?? (id === group.suggestedKeepId ? "keep" : "trash");
  const toggleBurst = (group: BurstGroup, id: string) =>
    setBurstMarks((marks) => new Map(marks).set(id, burstMark(group, id) === "keep" ? "trash" : "keep"));
  const decision = (group: BurstGroup) => {
    const keepList: string[] = [];
    const trashList: string[] = [];
    for (const asset of group.assets) (burstMark(group, asset.id) === "keep" ? keepList : trashList).push(asset.id);
    return { keepIds: keepList, trashIds: trashList };
  };

  const resolve = async (
    list: BurstGroup[],
    decide: (group: BurstGroup) => { keepIds: string[]; trashIds: string[] },
  ) => {
    if (busy() || !list.length) return;
    const keepList: string[] = [];
    const trashList: string[] = [];
    for (const group of list) {
      const decided = decide(group);
      keepList.push(...decided.keepIds);
      trashList.push(...decided.trashIds);
    }
    setBusy(true);
    try {
      const outcome = await commitWithUndo({
        queue,
        keepIds: keepList,
        trashIds: trashList,
        trashEnabled: trashEnabled(),
        ask,
        onRemoved: () => void 0,
        onRestored: reload,
      });
      if (!outcome) return;
      if (outcome.failed) reload();
      else {
        const done = new Set(list.map((group) => group.groupId));
        setGroups((current) => current.filter((group) => !done.has(group.groupId)));
        void loadCount();
      }
    } finally {
      setBusy(false);
    }
  };

  const stack = async (group: BurstGroup) => {
    if (busy()) return;
    setBusy(true);
    try {
      // the suggestion goes first, it becomes the stack's primary.
      await stacks.create([
        group.suggestedKeepId,
        ...group.assets.map((asset) => asset.id).filter((id) => id !== group.suggestedKeepId),
      ]);
      setGroups((current) => current.filter((g) => g.groupId !== group.groupId));
      void loadCount();
    } catch (error) {
      toast(`Failed to stack assets: ${(error as Error).message}`);
    } finally {
      setBusy(false);
    }
  };

  const suggestedBytes = createMemo(() =>
    groups().reduce(
      (sum, group) =>
        sum + group.assets.filter((asset) => asset.id !== group.suggestedKeepId).reduce((s, a) => s + a.fileSize, 0),
      0,
    ),
  );

  const flat = createMemo(() => (queue === "bursts" ? groups().flatMap((group) => group.assets) : items()));
  const open = (asset: CleanupAsset) => navigate(`${base}/photos/${asset.id}`);
  const neighbor = async (id: string, step: 1 | -1) => {
    const list = flat();
    const at = list.findIndex((asset) => asset.id === id);
    if (at >= 0 && at + step >= list.length && cursor()) await load(false);
    const next = flat();
    return at < 0 ? void 0 : next[at + step];
  };

  onSettled(() => {
    void load(true);
    void loadCount();
  });

  const subtitle = () => {
    const value = count();
    if (!value?.count) return "";
    if (queue === "space_hogs") {
      return `Your ${value.count === 1 ? "largest file takes" : `${value.count.toLocaleString()} largest files take`} up ${formatBytes(value.bytes)}`;
    }
    if (queue === "bursts") {
      return `${plural(value.count, "series", "series")} · pick the best, trash the rest · could free ${formatBytes(value.bytes)}`;
    }
    if (queue === "screenshots") {
      return value.count === 1
        ? "1 screenshot or screen recording"
        : `${value.count.toLocaleString()} screenshots and screen recordings`;
    }
    return `${plural(value.count, "photo that looks", "photos that look")} out of focus, too dark or blown out`;
  };

  return (
    <>
      <Title>{QUEUE_TITLES[queue]} · Cleanup · Imora</Title>
      <div class="mx-auto max-w-6xl px-4 pb-16 pt-6 sm:px-8">
        <header class="mb-5">
          <p class="text-[13px] muted">
            <a href="/utilities" class="hover:underline">
              Utilities
            </a>{" "}
            /{" "}
            <a href="/utilities/cleanup" class="hover:underline">
              Cleanup
            </a>
          </p>
          <h1 class="display mt-1 text-3xl">{QUEUE_TITLES[queue]}</h1>
          <p class="mt-1 text-[13px] tabular-nums muted">{subtitle()}</p>
          <Show when={count()?.analysedPercent !== void 0 && count()!.analysedPercent! < 100}>
            <p class="mt-1 text-[13px] faint">Analysing... {count()!.analysedPercent}% of library</p>
          </Show>
        </header>

        <Show when={queue === "blurry"}>
          <div class="mb-5 flex flex-wrap items-center gap-3">
            <div class="flex flex-wrap gap-1">
              <For each={REASONS}>
                {(value) => (
                  <button
                    class={[
                      "chip cursor-pointer py-1",
                      reason() !== value && "bg-transparent text-steel dark:text-silver",
                    ]}
                    aria-pressed={reason() === value ? "true" : "false"}
                    onClick={() => {
                      setReason(value);
                      reload();
                    }}
                  >
                    {value === "all" ? "All" : REASON_LABELS[value]}
                  </button>
                )}
              </For>
            </div>
            <label class="flex items-center gap-2 text-[13px] muted">
              Strictness
              <select
                class="rounded-lg bg-well px-2 py-1 text-[13px] text-ink dark:(bg-panel-raised text-snow)"
                value={strictness()}
                onChange={(event) => {
                  setStrictness(event.currentTarget.value as Strictness);
                  reload();
                }}
              >
                <For each={STRICTNESS}>
                  {(value) => <option value={value}>{value[0].toUpperCase() + value.slice(1)}</option>}
                </For>
              </select>
            </label>
            <div class="w-60">
              <Toggle
                label="Hide photos with faces"
                checked={hideFaces()}
                onChange={(value) => {
                  setHideFaces(value);
                  reload();
                }}
              />
            </div>
          </div>
        </Show>

        <Show when={queue === "space_hogs"}>
          <div class="mb-5 flex flex-wrap items-center gap-3">
            <div class="flex gap-1">
              <For each={TYPES}>
                {([value, label]) => (
                  <button
                    class={[
                      "chip cursor-pointer py-1",
                      type() !== value && "bg-transparent text-steel dark:text-silver",
                    ]}
                    aria-pressed={type() === value ? "true" : "false"}
                    onClick={() => {
                      setType(value);
                      reload();
                    }}
                  >
                    {label}
                  </button>
                )}
              </For>
            </div>
            <label class="flex items-center gap-2 text-[13px] muted">
              Min size
              <select
                class="rounded-lg bg-well px-2 py-1 text-[13px] text-ink dark:(bg-panel-raised text-snow)"
                value={String(minSize())}
                onChange={(event) => {
                  setMinSize(Number(event.currentTarget.value));
                  reload();
                }}
              >
                <For each={SPACE_HOG_MIN_SIZES}>
                  {(size) => <option value={String(size)}>{formatBytes(size)}</option>}
                </For>
              </select>
            </label>
          </div>
        </Show>

        <Show when={queue === "bursts" && groups().length}>
          <div class="mb-5 flex flex-wrap gap-2">
            <button
              class="btn-secondary px-4 py-2 text-[14px]"
              disabled={busy()}
              onClick={() => void resolve(groups(), (g) => ({ keepIds: g.assets.map((a) => a.id), trashIds: [] }))}
            >
              <IconCheck class="size-4" />
              Keep all on page
            </button>
            <button
              class="btn-primary px-4 py-2 text-[14px]"
              disabled={busy()}
              onClick={() => void resolve(groups(), decision)}
            >
              Accept suggestions on page ({formatBytes(suggestedBytes())})
            </button>
          </div>
        </Show>

        <Show
          when={flat().length || loading()}
          fallback={<p class="py-16 text-center text-lg muted">Nothing left to review here.</p>}
        >
          <Show when={queue === "space_hogs"}>
            <div class="list-card">
              <For each={items()} keyed={(asset) => asset.id}>
                {(asset) => (
                  <div class="list-row">
                    <button class="shrink-0 cursor-pointer" onClick={() => open(asset())} aria-label="Open in viewer">
                      <img
                        src={mediaUrl(asset().id, "thumbnail", undefined, asset().thumbhash)}
                        alt=""
                        draggable={false}
                        class="size-14 rounded-xl object-cover"
                      />
                    </button>
                    <div class="min-w-0 flex-1">
                      <p class="truncate text-[15px] font-medium">{asset().originalFileName}</p>
                      <p class="text-[13px] muted">
                        {formatDate(asset().localDateTime)}
                        {asset().inAlbum ? " · in album" : ""}
                      </p>
                    </div>
                    <p class="shrink-0 text-[15px] font-semibold tabular-nums text-grape dark:text-wisteria">
                      {formatBytes(asset().fileSize)}
                    </p>
                    <button class="btn-quiet" disabled={busy()} onClick={() => void keepIds([asset().id])}>
                      <IconCheck class="size-4" />
                      <span class="hidden sm:inline">Keep</span>
                    </button>
                    <button class="btn-danger" disabled={busy()} onClick={() => void trash([asset().id])}>
                      <IconTrash class="size-4" />
                      <span class="hidden sm:inline">Trash</span>
                    </button>
                  </div>
                )}
              </For>
            </div>
          </Show>

          <Show when={queue === "screenshots" || queue === "blurry"}>
            <Grid
              assets={items()}
              rowHeight={queue === "screenshots" ? 260 : 200}
              selection={selected.selection}
              onOpen={open}
              overlay={(asset) => (
                <Show when={asset.reason}>
                  {(value) => (
                    <span class="tile-badge pointer-events-none bottom-1.5 left-1.5">{REASON_LABELS[value()]}</span>
                  )}
                </Show>
              )}
            />
          </Show>

          <Show when={queue === "bursts"}>
            <div class="flex flex-col gap-4">
              <For each={groups()} keyed={(group) => group.groupId}>
                {(group) => {
                  const frame = () =>
                    group().assets.find((asset) => asset.id === frames().get(group().groupId)) ??
                    group().assets.find((asset) => asset.id === group().suggestedKeepId) ??
                    group().assets[0];
                  const seconds = () => {
                    const times = group().assets.map((asset) => Date.parse(asset.localDateTime));
                    return Math.round((Math.max(...times) - Math.min(...times)) / 100) / 10;
                  };
                  const decided = () => decision(group());
                  return (
                    <section class="surface p-4">
                      <div class="mb-3 flex flex-wrap items-baseline gap-x-3">
                        <h2 class="text-[15px] font-semibold">
                          {plural(group().assets.length, "photo", "photos")} in {seconds()} s
                        </h2>
                        <span class="text-[13px] muted">
                          {group().source === "burstId" ? "Camera burst" : "Same moment, visually similar"} ·{" "}
                          {formatDate(group().assets[0].localDateTime)}
                        </span>
                      </div>
                      <div class="grid gap-3 md:grid-cols-[1fr_auto]">
                        <div class="relative overflow-hidden rounded-2xl bg-well dark:bg-panel-raised">
                          <img
                            src={mediaUrl(frame().id, "preview", undefined, frame().thumbhash)}
                            alt={frame().originalFileName}
                            draggable={false}
                            class="max-h-[50vh] w-full cursor-pointer object-contain"
                            onClick={() => toggleBurst(group(), frame().id)}
                          />
                          <span
                            class={[
                              "absolute bottom-2 right-3 rounded-xl px-3 py-1 text-xs text-black",
                              burstMark(group(), frame().id) === "keep" ? "bg-green-400/90" : "bg-red-300/90",
                            ]}
                          >
                            {burstMark(group(), frame().id) === "keep" ? "Keep" : "Trash"}
                          </span>
                          <Show when={frame().id === group().suggestedKeepId}>
                            <span class="chip absolute left-3 top-3 bg-white/90 text-grape">Suggested</span>
                          </Show>
                          <button
                            class="absolute right-2 top-2 grid size-9 place-items-center rounded-full bg-black/35 text-white/85 transition hover:bg-black/55"
                            aria-label="View larger"
                            onClick={() => open(frame())}
                          >
                            <IconZoom class="size-4.5" />
                          </button>
                        </div>
                        <div class="flex flex-col justify-between gap-3">
                          <div class="flex flex-wrap gap-1.5 md:w-64">
                            <For each={group().assets} keyed={(asset) => asset.id}>
                              {(asset) => (
                                <button
                                  class={[
                                    "relative size-14 cursor-pointer overflow-hidden rounded-lg ring-2",
                                    burstMark(group(), asset().id) === "keep"
                                      ? "ring-green-500"
                                      : "ring-transparent opacity-60",
                                    frame().id === asset().id && "outline-2 outline-offset-2 outline-amethyst",
                                  ]}
                                  onMouseEnter={() => setFrames((map) => new Map(map).set(group().groupId, asset().id))}
                                  onClick={() => toggleBurst(group(), asset().id)}
                                  aria-label={burstMark(group(), asset().id) === "keep" ? "Keep" : "Trash"}
                                >
                                  <img
                                    src={mediaUrl(asset().id, "thumbnail", undefined, asset().thumbhash)}
                                    alt=""
                                    draggable={false}
                                    class="size-full object-cover"
                                  />
                                </button>
                              )}
                            </For>
                          </div>
                          <p class="text-[12px] faint md:w-64">
                            Click a photo to toggle keep or trash. You can keep more than one.
                          </p>
                          <div class="flex flex-wrap gap-2">
                            <button
                              class={decided().trashIds.length ? "btn-danger" : "btn-quiet"}
                              disabled={busy() || (!decided().keepIds.length && !decided().trashIds.length)}
                              onClick={() => void resolve([group()], decision)}
                            >
                              {decided().trashIds.length
                                ? decided().keepIds.length
                                  ? `Keep ${decided().keepIds.length}, trash ${decided().trashIds.length}`
                                  : `Trash all ${decided().trashIds.length}`
                                : `Keep all ${decided().keepIds.length}`}
                            </button>
                            <button
                              class="btn-quiet"
                              disabled={busy()}
                              onClick={() =>
                                void resolve([group()], (g) => ({ keepIds: g.assets.map((a) => a.id), trashIds: [] }))
                              }
                            >
                              <IconCheck class="size-4" />
                              Keep all
                            </button>
                            <button class="btn-quiet" disabled={busy()} onClick={() => void stack(group())}>
                              <IconStack class="size-4" />
                              Stack instead
                            </button>
                          </div>
                        </div>
                      </div>
                    </section>
                  );
                }}
              </For>
            </div>
          </Show>

          <Show when={loading()}>
            <div class="grid h-24 place-items-center">
              <Spinner />
            </div>
          </Show>
          <Show when={!loading() && cursor()}>
            <div class="mt-6 flex justify-center">
              <button class="btn-secondary px-5 py-2 text-[14px]" onClick={() => void load(false)}>
                Load more
              </button>
            </div>
          </Show>
        </Show>
      </div>

      <SelectionBar count={selected.count()} onClear={selected.clear}>
        <button class="btn-quiet" disabled={busy()} onClick={() => void keepIds(selected.ids())}>
          <IconCheck class="size-4.5" />
          Not a problem (keep)
        </button>
        <button class="btn-danger" disabled={busy()} onClick={() => void trash(selected.ids())}>
          <IconTrash class="size-4.5" />
          Trash {selected.count()} selected
        </button>
      </SelectionBar>

      <Confirm />

      <Show when={params.assetId && user()}>
        <Viewer
          id={params.assetId!}
          me={user()!}
          neighbor={neighbor}
          onNavigate={(id) => navigate(`${base}/photos/${id}`, { replace: true })}
          onClose={() => navigate(base, { replace: true })}
          leaves={(change) => change === "trash" || change === "delete" || change === "lock"}
          onRemoved={(ids) => {
            removeLocally(ids);
            void loadCount();
          }}
        />
      </Show>
    </>
  );
}

export default function CleanupQueue() {
  const params = useParams<{ queue: string }>();
  const slug = createMemo(() => (Object.hasOwn(SLUGS, params.queue) ? (params.queue as QueueSlug) : void 0));
  return (
    <Show when={slug()} keyed fallback={<p class="py-16 text-center text-lg">This page does not exist.</p>}>
      {(value) => <QueuePage slug={value} />}
    </Show>
  );
}
