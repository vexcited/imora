import { Title } from "@solidjs/meta";
import { useBeforeLeave, useNavigate, useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconBack from "~icons/tabler/arrow-back-up";
import IconCheck from "~icons/tabler/check";
import IconChevronLeft from "~icons/tabler/chevron-left";
import IconChevronRight from "~icons/tabler/chevron-right";
import IconCircleCheck from "~icons/tabler/circle-check-filled";
import IconHeart from "~icons/tabler/heart-filled";
import IconGrid from "~icons/tabler/layout-grid";
import IconSingle from "~icons/tabler/square";
import IconTrash from "~icons/tabler/trash";
import IconX from "~icons/tabler/x";

import Grid from "../cleanup/Grid";
import { createConfirm, confirmTrash, removedToast, skippedToast } from "../cleanup/actions";
import {
  browserTimeZone,
  burstMemberIds,
  chunk,
  cleanup,
  type CleanupAsset,
  dominantCity,
  monthDayLabel,
  monthDayShortLabel,
  nextUnreviewedDay,
  parseMonthDay,
  plural,
  REASON_LABELS,
  type RewindYear,
  shiftMonthDay,
} from "../cleanup/api";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import Toggle from "../components/Toggle";
import { toast } from "../components/Toast";
import { getFeatures, getMe } from "../queries";
import { formatBytes } from "../sharing/api";
import { mediaUrl } from "../viewer/api";
import Viewer from "../viewer/Viewer";

type Mark = "keep" | "fav" | "trash";
type Mode = "grid" | "one";
type Loaded = { year: number; assets: CleanupAsset[] };
type Summary = { kept: number; favorites: number; trashed: number; freed: number; streak?: number; next?: number };

const CYCLE: (Mark | undefined)[] = [void 0, "keep", "fav", "trash"];
const MODE_KEY = "imora.cleanup.mode";
const UP_NEXT = 8;
const marksKey = (monthDay: number) => `imora.cleanup.rewind.${monthDay}`;

const readMode = (): Mode => {
  try {
    return localStorage.getItem(MODE_KEY) === "one" ? "one" : "grid";
  } catch {
    return "grid";
  }
};

const readMarks = (monthDay: number): [string, Mark][] => {
  try {
    const parsed = JSON.parse(localStorage.getItem(marksKey(monthDay)) ?? "[]");
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
};

const writeMarks = (monthDay: number, marks: Map<string, Mark>) => {
  try {
    if (marks.size) localStorage.setItem(marksKey(monthDay), JSON.stringify([...marks]));
    else localStorage.removeItem(marksKey(monthDay));
  } catch {
    // private windows can refuse storage, the marks then only live on this page.
  }
};

const MarkBadge = (props: { mark?: Mark }) => (
  <Show when={props.mark}>
    {(mark) => (
      <>
        <span
          class={[
            "pointer-events-none absolute inset-0",
            mark() === "trash" ? "bg-black/45" : "ring-3 ring-inset",
            mark() === "keep" && "ring-green-500",
            mark() === "fav" && "ring-pink-500",
          ]}
        />
        <span
          class={[
            "pointer-events-none absolute left-1.5 top-1.5 grid size-7 place-items-center rounded-full text-white shadow",
            mark() === "keep" && "bg-green-500",
            mark() === "fav" && "bg-pink-500",
            mark() === "trash" && "bg-danger",
          ]}
        >
          {mark() === "keep" ? (
            <IconCheck class="size-4" />
          ) : mark() === "fav" ? (
            <IconHeart class="size-4" />
          ) : (
            <IconX class="size-4" />
          )}
        </span>
      </>
    )}
  </Show>
);

function RewindDay(props: { monthDay: number }) {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const user = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const trashEnabled = () => features()?.trash !== false;
  const { ask, Confirm } = createConfirm();
  const monthDay = untrack(() => props.monthDay);
  const date = monthDayLabel(monthDay);
  const base = `/utilities/cleanup/rewind/${monthDay}`;

  const [years, setYears] = createSignal<RewindYear[]>();
  const [loaded, setLoaded] = createSignal<Loaded[]>([]);
  const [marks, setMarks] = createSignal(new Map<string, Mark>());
  const [focused, setFocused] = createSignal<string>();
  const [mode, setMode] = createSignal<Mode>(readMode());
  const [hideReviewed, setHideReviewed] = createSignal(true);
  const [busy, setBusy] = createSignal<string>();
  const [done, setDone] = createSignal<Summary>();
  const [leaving, setLeaving] = createSignal<{ retry: () => void }>();
  const history: [string, Mark | undefined][][] = [];
  const [steps, setSteps] = createSignal(0);
  let bypass = false;

  const all = createMemo(() => loaded().flatMap((year) => year.assets));
  const byId = createMemo(() => new Map(all().map((asset) => [asset.id, asset])));
  const visible = (assets: CleanupAsset[]) => (hideReviewed() ? assets.filter((asset) => !asset.kept) : assets);
  const sections = createMemo(() =>
    loaded()
      .map((year) => ({ ...year, shown: visible(year.assets), city: dominantCity(year.assets) }))
      .filter((section) => section.shown.length > 0),
  );
  const flat = createMemo(() => sections().flatMap((section) => section.shown));
  const total = createMemo(() => (years() ?? []).reduce((sum, year) => sum + year.count, 0));
  const bursts = createMemo(() => burstMemberIds(all().filter((asset) => asset.type === "IMAGE")));
  const counts = createMemo(() => {
    const counted = { keep: 0, fav: 0, trash: 0, bytes: 0 };
    for (const [id, mark] of marks()) {
      counted[mark]++;
      if (mark === "trash") counted.bytes += byId().get(id)?.fileSize ?? 0;
    }
    return counted;
  });
  const left = () => Math.max(0, flat().length - marks().size);
  const current = createMemo(() => {
    const list = flat();
    const id = focused();
    return list.find((asset) => asset.id === id) ?? list.find((asset) => !marks().has(asset.id)) ?? list[0];
  });
  const upNext = createMemo(() => {
    const list = flat();
    const at = list.findIndex((asset) => asset.id === current()?.id);
    return list
      .slice(at + 1)
      .filter((asset) => !marks().has(asset.id))
      .slice(0, UP_NEXT);
  });

  const apply = (changes: [string, Mark | undefined][]) =>
    setMarks((previous) => {
      const next = new Map(previous);
      for (const [id, mark] of changes) {
        if (mark) next.set(id, mark);
        else next.delete(id);
      }
      writeMarks(monthDay, next);
      return next;
    });

  const set = (changes: [string, Mark | undefined][]) => {
    if (!changes.length) return;
    const now = marks();
    history.push(changes.map(([id]) => [id, now.get(id)]));
    setSteps(history.length);
    apply(changes);
  };

  const advance = (id: string) => {
    if (mode() !== "one") return;
    const list = flat();
    const at = list.findIndex((asset) => asset.id === id);
    const next = list.slice(at + 1).find((asset) => !marks().has(asset.id) && asset.id !== id);
    setFocused(next?.id);
  };

  const mark = (id: string | undefined, kind: Mark) => {
    if (!id) return;
    set([[id, kind]]);
    advance(id);
  };
  const cycle = (asset: CleanupAsset) => {
    setFocused(asset.id);
    set([[asset.id, CYCLE[(CYCLE.indexOf(marks().get(asset.id)) + 1) % CYCLE.length]]]);
  };
  const undo = () => {
    const previous = history.pop();
    setSteps(history.length);
    if (!previous) return;
    apply(previous);
    if (mode() === "one") setFocused(previous[0]?.[0]);
  };
  const keepRemaining = (assets: CleanupAsset[]) =>
    set(assets.filter((asset) => !marks().has(asset.id)).map((asset) => [asset.id, "keep"]));

  const load = async () => {
    try {
      const { years: found } = await cleanup.years(monthDay);
      setYears(found);
      const days = await Promise.all(found.map(async ({ year }) => ({ year, ...(await cleanup.day(monthDay, year)) })));
      setLoaded(days.map(({ year, assets }) => ({ year, assets })));
      const ids = new Set(days.flatMap((day) => day.assets.map((asset) => asset.id)));
      const saved = readMarks(monthDay).filter(([id]) => ids.has(id));
      if (saved.length) {
        apply(saved);
        toast("Restored your marks");
      }
    } catch (error) {
      setYears([]);
      toast(`Failed to load assets: ${(error as Error).message}`);
    }
  };

  const dropAssets = (ids: string[]) => {
    const gone = new Set(ids);
    const removed = new Map(
      loaded().map((year) => [year.year, year.assets.filter((asset) => gone.has(asset.id)).length]),
    );
    setLoaded((list) => list.map((year) => ({ ...year, assets: year.assets.filter((asset) => !gone.has(asset.id)) })));
    setYears((list) => list?.map((year) => ({ ...year, count: year.count - (removed.get(year.year) ?? 0) })));
    apply(ids.map((id) => [id, void 0]));
  };

  /** every mark in requests of at most 1,000 ids a list, the date completed by the last one. */
  const send = async (lists: { trash: string[]; fav: string[]; keep: string[] }, complete: boolean) => {
    const trash = chunk(lists.trash);
    const fav = chunk(lists.fav);
    const keepIds = chunk(lists.keep);
    const calls = Math.max(1, trash.length, fav.length, keepIds.length);
    const trashed: string[] = [];
    let skipped = 0;
    for (let i = 0; i < calls; i++) {
      setBusy(`Applying... ${i + 1} of ${calls}`);
      const result = await cleanup.commit({
        queue: "rewind",
        trashIds: trash[i] ?? [],
        favoriteIds: fav[i] ?? [],
        keepIds: keepIds[i] ?? [],
        ...(complete && i === calls - 1 ? { completeMonthDay: monthDay } : {}),
      });
      trashed.push(...result.trashed);
      skipped += result.skipped.length;
      // this chunk is on the server now, a retry after a later failure must not send it again.
      apply([...(trash[i] ?? []), ...(fav[i] ?? []), ...(keepIds[i] ?? [])].map((id) => [id, void 0]));
    }
    history.length = 0;
    setSteps(0);
    return { trashed, skipped };
  };

  const ids = (kind: Mark) => [...marks()].filter(([, value]) => value === kind).map(([id]) => id);

  const checked = async (trashIds: string[]) => {
    try {
      return await confirmTrash(ask, trashIds, trashEnabled());
    } catch {
      toast("Could not check the photos before trashing. Nothing was changed.");
      return false;
    }
  };

  const moveToTrash = async () => {
    const trashIds = ids("trash");
    if (!trashIds.length || busy() || !(await checked(trashIds))) return;
    try {
      const { trashed, skipped } = await send({ trash: trashIds, fav: [], keep: [] }, false);
      dropAssets(trashed);
      removedToast(trashed, trashEnabled(), () => void load());
      skippedToast(skipped);
    } catch (error) {
      toast(`Could not apply your marks. They are still marked. ${(error as Error).message}`);
    } finally {
      setBusy(undefined);
    }
  };

  /** the marks without finishing the date, for "apply and stop". */
  const applyMarks = async () => {
    const lists = { trash: ids("trash"), fav: ids("fav"), keep: ids("keep") };
    if (lists.trash.length && !(await checked(lists.trash))) return false;
    try {
      const { trashed, skipped } = await send(lists, false);
      removedToast(trashed, trashEnabled());
      skippedToast(skipped);
      return true;
    } catch (error) {
      toast(`Could not apply your marks. They are still marked. ${(error as Error).message}`);
      return false;
    } finally {
      setBusy(undefined);
    }
  };

  const finish = async () => {
    if (busy() || done() || !flat().length) return;
    const lists = { trash: ids("trash"), fav: ids("fav"), keep: ids("keep") };
    if (lists.trash.length && !(await checked(lists.trash))) return;
    const freed = counts().bytes;
    try {
      const { trashed, skipped } = await send(lists, true);
      dropAssets(trashed);
      removedToast(trashed, trashEnabled());
      skippedToast(skipped);
      const calendar = await cleanup.calendar(browserTimeZone()).catch(() => void 0);
      setDone({
        kept: lists.keep.length,
        favorites: lists.fav.length,
        trashed: trashed.length,
        freed,
        streak: calendar?.streak,
        next: calendar ? nextUnreviewedDay(calendar.days, monthDay) : void 0,
      });
    } catch (error) {
      toast(`Could not finish the day. Your marks are kept. ${(error as Error).message}`);
    } finally {
      setBusy(undefined);
    }
  };

  useBeforeLeave((event) => {
    if (bypass || event.defaultPrevented || !marks().size || done()) return;
    if (typeof event.to === "string" && event.to.startsWith(`${base}/photos/`)) return;
    if (typeof event.to === "string" && event.to === base && params.assetId) return;
    event.preventDefault();
    setLeaving({ retry: () => event.retry(true) });
  });

  const leave = async (how: "discard" | "apply") => {
    const pending = leaving();
    if (how === "apply" && !(await applyMarks())) return;
    if (how === "discard") apply([...marks().keys()].map((id) => [id, void 0]));
    setLeaving(undefined);
    bypass = true;
    pending?.retry();
  };

  const open = (asset: CleanupAsset | undefined) => {
    if (asset) navigate(`${base}/photos/${asset.id}`);
  };
  const neighbor = async (id: string, step: 1 | -1) => {
    const list = flat();
    const at = list.findIndex((asset) => asset.id === id);
    return at < 0 ? void 0 : list[at + step];
  };

  onSettled(() => {
    void load();
    const onKey = (event: KeyboardEvent) => {
      if (params.assetId || done() || leaving() || event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement;
      if (target.closest("input, textarea, select, dialog[open]")) return;
      const id = mode() === "one" ? current()?.id : focused();
      const key = event.key.toLowerCase();
      if (event.key === "Enter" && event.shiftKey) void finish();
      else if (key === "k" && !event.shiftKey) mark(id, "keep");
      else if (key === "f" && !event.shiftKey) mark(id, "fav");
      else if (event.key === "Delete" || event.key === "Backspace") mark(id, "trash");
      else if (key === "z" && !event.shiftKey) undo();
      else if (event.key === " " && !target.closest("button, a")) open(byId().get(id ?? ""));
      else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
        const list = flat();
        const at = list.findIndex((asset) => asset.id === id);
        const next = list[Math.max(0, Math.min(list.length - 1, at + (event.key === "ArrowRight" ? 1 : -1)))];
        if (next) setFocused(next.id);
      } else return;
      event.preventDefault();
    };
    const onUnload = (event: BeforeUnloadEvent) => {
      if (marks().size && !done()) event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("beforeunload", onUnload);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("beforeunload", onUnload);
    };
  });

  const yearsAgo = (year: number) => {
    const count = new Date().getFullYear() - year;
    return count > 0 ? plural(count, "year ago", "years ago") : "This year";
  };

  const hints = (asset: CleanupAsset) => {
    const list: { text: string; href: string }[] = [];
    if (asset.reason) {
      const text = {
        blurry: "This photo looks blurry",
        dark: "This photo looks too dark",
        bright: "This photo looks overexposed",
      }[asset.reason];
      list.push({ text, href: "/utilities/cleanup/blurry" });
    }
    if (bursts().has(asset.id))
      list.push({ text: "Taken in a burst with other photos", href: "/utilities/cleanup/bursts" });
    return list;
  };

  return (
    <>
      <Title>{date} · Cleanup · Imora</Title>
      <div class="mx-auto max-w-6xl px-4 pb-40 pt-6 sm:px-8">
        <header class="mb-5 flex flex-wrap items-end gap-3">
          <div class="min-w-0">
            <p class="text-[13px] muted">
              <a href="/utilities" class="hover:underline">
                Utilities
              </a>{" "}
              /{" "}
              <a href="/utilities/cleanup" class="hover:underline">
                Cleanup
              </a>{" "}
              / Rewind
            </p>
            <div class="mt-1 flex items-center gap-1">
              <button
                class="btn-quiet size-9 px-0"
                aria-label="Previous day"
                onClick={() => navigate(`/utilities/cleanup/rewind/${shiftMonthDay(monthDay, -1)}`)}
              >
                <IconChevronLeft class="size-5" />
              </button>
              <h1 class="display text-3xl">{date}</h1>
              <button
                class="btn-quiet size-9 px-0"
                aria-label="Next day"
                onClick={() => navigate(`/utilities/cleanup/rewind/${shiftMonthDay(monthDay, 1)}`)}
              >
                <IconChevronRight class="size-5" />
              </button>
            </div>
            <Show when={years()}>
              {(list) => (
                <p class="mt-1 text-[13px] tabular-nums muted">
                  {plural(total(), "photo", "photos")} · taken on this day in{" "}
                  {list().length === 1 ? "1 year" : `${list().length} different years`}
                </p>
              )}
            </Show>
          </div>
          <div class="ml-auto flex flex-wrap items-center gap-2">
            <div class="flex rounded-full bg-well p-0.5 dark:bg-panel-raised" role="group" aria-label="Mode">
              <For
                each={
                  [
                    ["grid", "Grid", IconGrid],
                    ["one", "One at a time", IconSingle],
                  ] as const
                }
              >
                {([value, label, Icon]) => (
                  <button
                    class={[
                      "btn px-3 py-1.5 text-[13px]",
                      mode() === value ? "bg-card shadow dark:bg-panel" : "text-steel dark:text-silver",
                    ]}
                    aria-pressed={mode() === value ? "true" : "false"}
                    onClick={() => {
                      setMode(value);
                      try {
                        localStorage.setItem(MODE_KEY, value);
                      } catch {
                        // the mode then lasts for this page only.
                      }
                    }}
                  >
                    <Icon class="size-4" />
                    {label}
                  </button>
                )}
              </For>
            </div>
            <div class="w-44">
              <Toggle label="Hide reviewed" checked={hideReviewed()} onChange={setHideReviewed} />
            </div>
          </div>
        </header>

        <Show when={years()} fallback={<Spinner />}>
          <Show
            when={flat().length}
            fallback={
              <p class="py-16 text-center text-lg">
                {total() ? "Every photo of this date has been reviewed." : "No photos were taken on this date."}
              </p>
            }
          >
            <Show
              when={mode() === "one"}
              fallback={
                <div class="flex flex-col gap-8">
                  <For each={sections()} keyed={(section) => section.year}>
                    {(section) => (
                      <section>
                        <div class="mb-3 flex flex-wrap items-baseline gap-x-3 gap-y-1">
                          <h2 class="display text-xl">{section().year}</h2>
                          <span class="text-[13px] muted">
                            {yearsAgo(section().year)} · {plural(section().shown.length, "photo", "photos")}
                            {section().city ? ` · ${section().city}` : ""}
                          </span>
                          <Show
                            when={section().shown.some((asset) => !marks().has(asset.id))}
                            fallback={
                              <span class="ml-auto flex items-center gap-1 text-[13px] font-medium text-green-600 dark:text-green-400">
                                <IconCircleCheck class="size-4" />
                                Year reviewed
                              </span>
                            }
                          >
                            <button
                              class="btn-secondary ml-auto px-4 py-1.5 text-[13px]"
                              onClick={() => keepRemaining(section().shown)}
                            >
                              <IconCheck class="size-4" />
                              Keep all remaining
                            </button>
                          </Show>
                        </div>
                        <Grid
                          assets={section().shown}
                          rowHeight={180}
                          onClick={cycle}
                          overlay={(asset) => (
                            <>
                              <MarkBadge mark={marks().get(asset.id)} />
                              <Show when={focused() === asset.id}>
                                <span class="pointer-events-none absolute inset-0 ring-3 ring-inset ring-amethyst" />
                              </Show>
                              <button
                                class="absolute bottom-1.5 right-1.5 grid size-7 place-items-center rounded-full bg-black/40 text-white opacity-0 transition group-hover:opacity-100"
                                aria-label="Open in viewer"
                                title="Open in viewer (Space)"
                                onClick={(event) => {
                                  event.stopPropagation();
                                  open(asset);
                                }}
                              >
                                <IconSingle class="size-3.5" />
                              </button>
                            </>
                          )}
                        />
                      </section>
                    )}
                  </For>
                  <div class="surface flex flex-wrap items-center justify-between gap-3 p-5">
                    <p class="text-[15px]">That's every photo from {date}.</p>
                    <button class="btn-primary" disabled={!!busy()} onClick={() => void finish()}>
                      <IconCircleCheck class="size-4.5" />
                      Finish {monthDayShortLabel(monthDay)}
                    </button>
                  </div>
                </div>
              }
            >
              <Show when={current()}>
                {(asset) => (
                  <div class="grid gap-5 lg:grid-cols-[1fr_16rem]">
                    <div class="flex flex-col items-center gap-4">
                      <div class="relative overflow-hidden rounded-2xl">
                        <img
                          src={mediaUrl(asset().id, "preview", undefined, asset().thumbhash)}
                          alt={asset().originalFileName}
                          draggable={false}
                          class="max-h-[52vh] max-w-full cursor-zoom-in rounded-2xl bg-well object-contain dark:bg-panel-raised"
                          onClick={() => open(asset())}
                        />
                        <MarkBadge mark={marks().get(asset().id)} />
                      </div>
                      <p class="text-[13px] tabular-nums muted">
                        {new Date(asset().localDateTime).getUTCFullYear()} ·{" "}
                        {yearsAgo(new Date(asset().localDateTime).getUTCFullYear())}
                        {asset().city ? ` · ${asset().city}` : ""} · {formatBytes(asset().fileSize)}
                      </p>
                      <div class="flex flex-wrap justify-center gap-2">
                        <button class="btn-secondary" onClick={() => mark(asset().id, "keep")}>
                          <IconCheck class="size-4" />
                          Keep <kbd class="text-[11px] opacity-60">K</kbd>
                        </button>
                        <button class="btn-secondary" onClick={() => mark(asset().id, "fav")}>
                          <IconHeart class="size-4" />
                          Favorite <kbd class="text-[11px] opacity-60">F</kbd>
                        </button>
                        <button
                          class="btn border border-danger/40 px-6 py-3 text-[15px] text-danger hover:bg-danger/8 dark:(border-danger-dark/50 text-danger-dark)"
                          onClick={() => mark(asset().id, "trash")}
                        >
                          <IconTrash class="size-4" />
                          Mark for trash <kbd class="text-[11px] opacity-60">Del</kbd>
                        </button>
                      </div>
                      <Show when={upNext().length}>
                        <div class="w-full">
                          <p class="mb-2 text-[12px] font-medium uppercase tracking-wide muted">Up next</p>
                          <div class="flex gap-1.5 overflow-x-auto">
                            <For each={upNext()} keyed={(next) => next.id}>
                              {(next) => (
                                <button class="shrink-0" onClick={() => setFocused(next().id)}>
                                  <img
                                    src={mediaUrl(next().id, "thumbnail", undefined, next().thumbhash)}
                                    alt=""
                                    draggable={false}
                                    class="size-16 rounded-lg object-cover"
                                  />
                                </button>
                              )}
                            </For>
                          </div>
                        </div>
                      </Show>
                    </div>
                    <Show when={hints(asset()).length}>
                      <aside class="surface h-fit p-4">
                        <p class="mb-2 text-[12px] font-medium uppercase tracking-wide muted">Hints</p>
                        <For each={hints(asset())}>
                          {(hint) => (
                            <a
                              href={hint.href}
                              class="block py-1 text-[14px] text-grape hover:underline dark:text-wisteria"
                            >
                              {hint.text}
                            </a>
                          )}
                        </For>
                        <Show when={asset().reason}>
                          {(reason) => <p class="mt-2 text-[12px] faint">{REASON_LABELS[reason()]}</p>}
                        </Show>
                      </aside>
                    </Show>
                  </div>
                )}
              </Show>
            </Show>
          </Show>
        </Show>
      </div>

      <Show when={years() && flat().length && !done()}>
        <div class="fixed inset-x-0 bottom-4 z-20 flex justify-center px-4 lg:left-64">
          <div class="flex max-w-full flex-wrap items-center gap-2 rounded-3xl border border-hairline bg-card/95 px-4 py-2.5 shadow-xl shadow-black/10 backdrop-blur-xl dark:(border-hairline-dark bg-panel-raised/95 shadow-black/50)">
            <span class="px-1 text-[13px] tabular-nums muted">
              {counts().keep} kept · {counts().fav} ♥ · {counts().trash} to trash ({formatBytes(counts().bytes)}) ·{" "}
              {left()} left as is
            </span>
            <button class="btn-quiet" disabled={!steps()} onClick={undo} title="Undo (Z)">
              <IconBack class="size-4" />
              Undo
            </button>
            <button class="btn-danger" disabled={!counts().trash || !!busy()} onClick={() => void moveToTrash()}>
              <IconTrash class="size-4" />
              Move {counts().trash} to trash
            </button>
            <button
              class="btn-primary px-5 py-2 text-[14px]"
              disabled={!!busy()}
              onClick={() => void finish()}
              title="Shift+Enter"
            >
              {busy() ?? `Finish ${monthDayShortLabel(monthDay)}`}
            </button>
          </div>
        </div>
      </Show>

      <Dialog open={!!done()} title={`${date} cleaned up`} onClose={() => navigate("/utilities/cleanup")}>
        <Show when={done()}>
          {(summary) => (
            <div class="flex flex-col gap-4 pb-2">
              <div class="grid grid-cols-3 gap-2 text-center">
                <div class="rounded-2xl bg-well p-3 dark:bg-panel-raised">
                  <p class="display text-2xl tabular-nums">{summary().kept + summary().favorites}</p>
                  <p class="text-[12px] muted">Kept</p>
                </div>
                <div class="rounded-2xl bg-well p-3 dark:bg-panel-raised">
                  <p class="display text-2xl tabular-nums">{summary().favorites}</p>
                  <p class="text-[12px] muted">Favorites</p>
                </div>
                <div class="rounded-2xl bg-well p-3 dark:bg-panel-raised">
                  <p class="display text-2xl tabular-nums">{summary().trashed}</p>
                  <p class="text-[12px] muted">Trashed</p>
                </div>
              </div>
              <p class="text-center text-[14px] muted">
                {formatBytes(summary().freed)} freed
                {summary().streak ? ` · ${summary().streak}-day streak` : ""}
              </p>
              <div class="flex flex-wrap justify-end gap-2">
                <button class="btn-quiet" onClick={() => navigate("/utilities/cleanup")}>
                  Back to Cleanup
                </button>
                <Show when={summary().next}>
                  {(next) => (
                    <button class="btn-primary py-2.5" onClick={() => navigate(`/utilities/cleanup/rewind/${next()}`)}>
                      Next day: {monthDayShortLabel(next())}
                    </button>
                  )}
                </Show>
              </div>
            </div>
          )}
        </Show>
      </Dialog>

      <Dialog
        open={!!leaving()}
        title={`${plural(marks().size, "photo is", "photos are")} marked`}
        onClose={() => setLeaving(undefined)}
        footer={
          <>
            <button class="btn-quiet" disabled={!!busy()} onClick={() => setLeaving(undefined)}>
              Keep going
            </button>
            <button class="btn-danger" disabled={!!busy()} onClick={() => void leave("discard")}>
              Discard marks
            </button>
            <button class="btn-primary py-2.5" disabled={!!busy()} onClick={() => void leave("apply")}>
              {busy() ?? "Apply and stop"}
            </button>
          </>
        }
      >
        <p class="text-[15px] muted">
          Nothing has been applied yet. Your marks stay on this device until you finish, so you can also come back to
          them later.
        </p>
      </Dialog>

      <Confirm />

      <Show when={params.assetId && user()}>
        <Viewer
          id={params.assetId!}
          me={user()!}
          neighbor={neighbor}
          onNavigate={(id) => navigate(`${base}/photos/${id}`, { replace: true })}
          onClose={(id) => {
            setFocused(id);
            navigate(base, { replace: true });
          }}
          leaves={(change) => change === "trash" || change === "delete" || change === "lock"}
          onRemoved={(removed) => dropAssets(removed)}
        />
      </Show>
    </>
  );
}

export default function CleanupRewind() {
  const params = useParams<{ monthDay: string }>();
  const monthDay = createMemo(() => parseMonthDay(params.monthDay));
  return (
    <Show when={monthDay()} keyed fallback={<p class="py-16 text-center text-lg">This date does not exist.</p>}>
      {(day) => <RewindDay monthDay={day} />}
    </Show>
  );
}
