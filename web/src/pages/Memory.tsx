import { Title } from "@solidjs/meta";
import { useBeforeLeave, useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show, untrack } from "solid-js";
import IconCake from "~icons/tabler/cake";
import IconCardsOff from "~icons/tabler/cards";
import IconChevronDown from "~icons/tabler/chevron-down";
import IconChevronLeft from "~icons/tabler/chevron-left";
import IconChevronRight from "~icons/tabler/chevron-right";
import IconDots from "~icons/tabler/dots-vertical";
import IconDownload from "~icons/tabler/download";
import IconHeart from "~icons/tabler/heart";
import IconHeartFilled from "~icons/tabler/heart-filled";
import IconPhotoMinus from "~icons/tabler/photo-minus";
import IconPhotoSearch from "~icons/tabler/photo-search";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconPause from "~icons/tabler/player-pause-filled";
import IconPlay from "~icons/tabler/player-play-filled";
import IconVolume from "~icons/tabler/volume";
import IconVolumeOff from "~icons/tabler/volume-off";
import IconX from "~icons/tabler/x";

import AlbumPicker from "../albums/AlbumPicker";
import { albums, type Album } from "../albums/api";
import SelectionBar from "../components/SelectionBar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import {
  hideAssets,
  loadMemory,
  type Memory,
  memories,
  memoryList,
  rememberListScroll,
  updateMemory,
} from "../memories/api";
import { confetti } from "../memories/confetti";
import { birthdayAge, isBirthday, memoryTitle } from "../memories/format";
import { memoriesHref, memoryHref } from "../memories/MemoryCard";
import { getMe, getPreferences } from "../queries";
import { toTile } from "../search/api";
import ResultsGrid, { type ResultsController } from "../search/ResultsGrid";
import { downloadArchive, formatBytes, sharedLinks } from "../sharing/api";
import LinkDialog from "../sharing/LinkDialog";
import type { TimelineAsset } from "../timeline/api";
import { createSelection } from "../timeline/selection";
import { placeholder } from "../timeline/Timeline";
import { type Asset, assets, mediaUrl, playbackUrl } from "../viewer/api";
import Viewer from "../viewer/Viewer";

const fullDate = (localDateTime: string) =>
  new Date(localDateTime).toLocaleDateString(undefined, {
    month: "long",
    day: "numeric",
    year: "numeric",
    timeZone: "UTC",
  });

/** a neighbouring memory, dimmed beside the current one. */
function Beside(props: { memory?: Memory; label: string; href?: string; align: "left" | "right" }) {
  return (
    <div
      class={[
        "hidden h-1/2 w-[18vw] shrink-0 md:block",
        props.memory ? "opacity-30 transition hover:opacity-75" : "invisible",
      ]}
    >
      <Show when={props.memory}>
        {(memory) => (
          <a class="relative block size-full overflow-hidden rounded-2xl" href={props.href}>
            <img
              class="size-full object-cover"
              src={mediaUrl(memory().assets[0].id, "preview", undefined, memory().assets[0].thumbhash)}
              alt=""
              draggable="false"
            />
            <span
              class={[
                "absolute bottom-4 text-white drop-shadow",
                props.align === "left" ? "right-4 text-right" : "left-4 text-left",
              ]}
            >
              <span class="block text-xs font-semibold uppercase tracking-wide text-white/80">{props.label}</span>
              <span class="block text-xl">{memoryTitle(memory())}</span>
            </span>
          </a>
        )}
      </Show>
    </div>
  );
}

export default function MemoryPage() {
  const navigate = useNavigate();
  const params = useParams<{ id: string; assetId?: string }>();
  const [search] = useSearchParams<{ assetId?: string }>();
  const user = createMemo(() => getMe());
  const picked = createSelection();
  const [picking, setPicking] = createSignal(false);
  const [sharing, setSharing] = createSignal<string[]>();
  const [menu, setMenu] = createSignal(false);
  const [galleryInView, setGalleryInView] = createSignal(false);
  const [paused, setPaused] = createSignal(false);
  const [ready, setReady] = createSignal(false);
  const [progress, setProgress] = createSignal(0);
  const [muted, setMuted] = createSignal(true);
  const [info, setInfo] = createSignal<Asset>();
  let grid: ResultsController | undefined;
  let gallery!: HTMLDivElement;
  let story!: HTMLElement;
  let video: HTMLVideoElement | undefined;
  let opened = false;

  const assetId = () => (typeof search.assetId === "string" ? search.assetId : undefined);

  // the memories list only keeps its scroll for a way back to it.
  useBeforeLeave((event) => {
    if (typeof event.to === "string" && !event.to.startsWith("/memories")) rememberListScroll(void 0);
  });

  createEffect(
    () => params.id,
    (id) =>
      untrack(() => {
        loadMemory(id)
          .then((memory) => {
            if (!memory) navigate(memoriesHref(), { replace: true });
          })
          .catch(() => navigate(memoriesHref(), { replace: true }));
      }),
  );

  const current = createMemo(() => {
    const list = memoryList();
    const index = list?.findIndex((memory) => memory.id === params.id) ?? -1;
    if (!list || index < 0) return undefined;
    const memory = list[index];
    const assetIndex = memory.assets.findIndex((asset) => asset.id === assetId());
    return { memory, assetIndex, asset: memory.assets[assetIndex], previous: list[index - 1], next: list[index + 1] };
  });

  // a memory opened without a photo, or with one it no longer holds, starts at its first photo.
  createEffect(
    () => current(),
    (state) => {
      if (state && state.assetIndex < 0 && state.memory.assets[0]) {
        untrack(() => navigate(memoryHref(state.memory), { replace: true }));
      }
    },
  );

  // a birthday memory opens with confetti falling over the whole story.
  let party: HTMLDivElement | undefined;
  createEffect(
    () => current()?.memory,
    (memory, previous) => {
      if (!memory || memory.id === previous?.id || !isBirthday(memory) || !party) return;
      confetti(party, {
        amount: 200,
        x: [-5, 5],
        y: [0, 0.1],
        delay: [0, 1500],
        duration: 4000,
        size: 8,
        fall: "100vh",
      });
    },
  );

  const hrefs = createMemo(() => {
    const state = current();
    if (!state || state.assetIndex < 0) return {};
    const { memory, assetIndex, previous, next } = state;
    return {
      previous:
        assetIndex > 0
          ? memoryHref(memory, memory.assets[assetIndex - 1].id)
          : previous && memoryHref(previous, previous.assets.at(-1)!.id),
      next:
        assetIndex < memory.assets.length - 1
          ? memoryHref(memory, memory.assets[assetIndex + 1].id)
          : next && memoryHref(next, next.assets[0].id),
      previousMemory: previous && memoryHref(previous),
      nextMemory: next && memoryHref(next),
    };
  });

  const go = (href: string | undefined, replace = false) => {
    if (href && !params.assetId) navigate(href, { replace, scroll: false });
  };

  // photos advance after a few seconds, videos when they end. the story holds still while the gallery,
  // the viewer or the menu is in front of it.
  const holding = () => paused() || galleryInView() || menu() || !!params.assetId;
  let frame = 0;
  let started = 0;
  let before = 0;

  const stopClock = () => {
    cancelAnimationFrame(frame);
    if (started) before += performance.now() - started;
    started = 0;
  };

  const advance = () => {
    const next = hrefs().next;
    if (next) go(next, true);
    else setPaused(true);
  };

  // how long a photo stays up, the `memories.duration` preference.
  const preferences = createMemo(() => getPreferences());
  let seconds = 5;
  createEffect(
    () => preferences()?.memories.duration,
    (duration) => {
      seconds = duration || 5;
    },
  );

  const tick = () => {
    const elapsed = before + performance.now() - started;
    const value = Math.min(1, elapsed / (seconds * 1000));
    setProgress(value);
    if (value >= 1) {
      started = 0;
      advance();
    } else frame = requestAnimationFrame(tick);
  };

  createEffect(
    () => current()?.asset?.id,
    (id) => {
      untrack(() => {
        cancelAnimationFrame(frame);
        started = 0;
        before = 0;
        setProgress(0);
        setReady(false);
        setInfo(undefined);
      });
      if (id)
        assets.get(id).then(
          (asset) => untrack(() => current()?.asset?.id === id && setInfo(asset)),
          () => {},
        );
    },
  );

  createEffect(
    () => [ready(), holding(), current()?.asset?.type] as const,
    ([isReady, hold, type]) => {
      if (type === "VIDEO") {
        if (!video) return;
        if (hold || !isReady) video.pause();
        else video.play().catch(() => untrack(() => setPaused(true)));
        return;
      }
      if (!isReady || hold) {
        stopClock();
      } else if (!started) {
        started = performance.now();
        frame = requestAnimationFrame(tick);
      }
    },
  );

  onCleanup(() => cancelAnimationFrame(frame));

  const onKey = (event: KeyboardEvent) => {
    if (params.assetId || event.defaultPrevented || event.metaKey || event.ctrlKey) return;
    if ((event.target as HTMLElement).closest("input, textarea, dialog")) return;
    if (event.key === "ArrowRight" || event.key === "d") go(hrefs().next);
    else if (event.key === "ArrowLeft" || event.key === "a") go(hrefs().previous);
    else if (event.key === "Escape") {
      if (picked.count()) picked.clear();
      else navigate(memoriesHref());
    } else if (event.key === " ") {
      event.preventDefault();
      setPaused((value) => !value);
    }
  };

  onSettled(() => {
    document.addEventListener("keydown", onKey);
    const observer = new IntersectionObserver(([entry]) => setGalleryInView(entry.intersectionRatio < 0.6), {
      threshold: [0, 0.6, 1],
    });
    observer.observe(story);
    return () => {
      document.removeEventListener("keydown", onKey);
      observer.disconnect();
    };
  });

  // horizontal swipes on the photo step through the story.
  let touchX: number | undefined;
  const onTouchStart = (event: TouchEvent) =>
    (touchX = event.touches.length === 1 ? event.touches[0].clientX : undefined);
  const onTouchEnd = (event: TouchEvent) => {
    if (touchX === undefined) return;
    const dx = event.changedTouches[0].clientX - touchX;
    touchX = undefined;
    if (Math.abs(dx) > 50) go(dx < 0 ? hrefs().next : hrefs().previous);
  };

  const toggleSaved = async () => {
    const memory = current()?.memory;
    if (!memory) return;
    const isSaved = !memory.isSaved;
    try {
      await memories.update(memory.id, { isSaved });
      updateMemory(memory.id, (m) => ({ ...m, isSaved }));
      toast(isSaved ? "Added to favorites" : "Removed from favorites");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  // leaves before removing, so the url never points at something gone.
  const removeMemory = async () => {
    setMenu(false);
    const state = current();
    if (!state) return;
    const target = hrefs().nextMemory ?? hrefs().previousMemory ?? memoriesHref();
    navigate(target, { replace: true });
    try {
      await memories.remove(state.memory.id);
      updateMemory(state.memory.id, () => undefined);
      toast("Removed memory");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const removePhoto = async () => {
    setMenu(false);
    const state = current();
    if (!state?.asset) return;
    if (state.memory.assets.length === 1) return removeMemory();
    const { memory, asset } = state;
    navigate(hrefs().next ?? hrefs().previous ?? memoriesHref(), { replace: true });
    try {
      await memories.removeAssets(memory.id, [asset.id]);
      updateMemory(memory.id, (m) => ({ ...m, assets: m.assets.filter((a) => a.id !== asset.id) }));
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const tiles = createMemo(() => current()?.memory.assets.map(toTile) ?? []);
  // the viewer walks the photos of this memory and the ones beside it, like gallery's.
  const viewerAssets = createMemo(() => {
    const state = current();
    if (!state) return [];
    return [...(state.previous?.assets ?? []), ...state.memory.assets, ...(state.next?.assets ?? [])].map(toTile);
  });
  // gallery keeps the story's photo, and `isSaved`, in the query of both urls.
  const storyQuery = () => {
    const query = new URLSearchParams({
      ...(assetId() && { assetId: assetId()! }),
      ...(new URLSearchParams(window.location.search).get("isSaved") === "true" && { isSaved: "true" }),
    }).toString();
    return query ? `?${query}` : "";
  };
  const storyUrl = () => `/memories/${params.id}${storyQuery()}`;
  const viewerUrl = (id: string) => `/memories/${params.id}/photos/${id}${storyQuery()}`;

  const neighbor = async (id: string, step: 1 | -1) => {
    const list = viewerAssets();
    const index = list.findIndex((tile) => tile.id === id);
    return index < 0 ? undefined : list[index + step];
  };

  const open = (asset: TimelineAsset) => {
    opened = true;
    navigate(viewerUrl(asset.id));
  };

  const download = async () => {
    try {
      const archive = await downloadArchive("memory", { assetIds: picked.ids() });
      const parts = archive.archives.length > 1 ? ` in ${archive.archives.length} archives` : "";
      toast(`Downloading ${formatBytes(archive.totalSize)}${parts}`);
      picked.clear();
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const addTo = async (album: Album) => {
    setPicking(false);
    const added = (await albums.addAssets(album.id, picked.ids())).filter((r) => r.success).length;
    picked.clear();
    toast(
      added ? `Added ${added} to ${album.albumName || "the album"}` : `Already in ${album.albumName || "the album"}`,
    );
  };

  const Story = (
    <section ref={story} class="flex h-[calc(100dvh-3.5rem)] flex-col bg-[#101014] text-white" aria-label="Memory">
      <div class="pointer-events-none fixed inset-x-0 -top-12 z-10 h-screen overflow-hidden" aria-hidden="true">
        <div ref={party} class="absolute left-1/2 top-0" />
      </div>
      <Show
        when={current()?.asset && current()}
        fallback={
          <div class="grid flex-1 place-items-center">
            <Spinner />
          </div>
        }
      >
        {(state) => (
          <>
            <div class="grid grid-cols-1 items-center gap-2 px-3 pb-2 pt-3 md:grid-cols-[1fr_minmax(0,2fr)_1fr] md:px-5">
              <div class="flex min-w-0 items-center gap-2">
                <a
                  class="btn-quiet size-10 shrink-0 px-0 text-white hover:bg-white/10"
                  href={memoriesHref()}
                  aria-label="Close"
                >
                  <IconX class="size-5" />
                </a>
                <h1 class="flex min-w-0 items-center gap-2 text-lg font-medium">
                  <Show when={isBirthday(state().memory)}>
                    <IconCake class="size-5 shrink-0" />
                  </Show>
                  <span class="truncate">{memoryTitle(state().memory)}</span>
                </h1>
              </div>
              <div class="flex min-w-0 items-center gap-2">
                <button
                  class="btn-quiet size-9 shrink-0 px-0 text-white hover:bg-white/10"
                  aria-label={paused() ? "Play memories" : "Pause memories"}
                  onClick={() => setPaused((value) => !value)}
                >
                  <Show when={paused()} fallback={<IconPause class="size-4" />}>
                    <IconPlay class="size-4" />
                  </Show>
                </button>
                <div class="flex min-w-0 flex-1 items-center gap-1">
                  <For each={state().memory.assets}>
                    {(asset, index) => (
                      <a
                        class="relative block h-5 flex-1"
                        href={memoryHref(state().memory, asset.id)}
                        aria-label={`Photo ${index() + 1}`}
                        onClick={(event) => {
                          event.preventDefault();
                          go(memoryHref(state().memory, asset.id), true);
                        }}
                      >
                        <span class="absolute inset-x-0 top-1/2 h-0.5 -translate-y-1/2 rounded-full bg-white/30" />
                        <span
                          class="absolute left-0 top-1/2 h-0.5 -translate-y-1/2 rounded-full bg-white"
                          style={{
                            width: `${
                              index() < state().assetIndex ? 100 : index() > state().assetIndex ? 0 : progress() * 100
                            }%`,
                          }}
                        />
                      </a>
                    )}
                  </For>
                </div>
                <span class="shrink-0 text-sm tabular-nums text-white/70">
                  {state().assetIndex + 1} of {state().memory.assets.length}
                </span>
                <Show when={state().memory.assets.some((asset) => asset.type === "VIDEO")}>
                  <button
                    class="btn-quiet size-9 shrink-0 px-0 text-white hover:bg-white/10"
                    aria-label={muted() ? "Unmute memories" : "Mute memories"}
                    onClick={() => setMuted((value) => !value)}
                  >
                    <Show when={muted()} fallback={<IconVolume class="size-4.5" />}>
                      <IconVolumeOff class="size-4.5" />
                    </Show>
                  </button>
                </Show>
              </div>
            </div>

            <div class="flex min-h-0 flex-1 items-center justify-center gap-6 px-3 pb-2 md:gap-10 md:px-0">
              <Beside memory={state().previous} label="Previous" href={hrefs().previousMemory} align="left" />
              <div
                class="relative h-full min-w-0 flex-1 overflow-hidden rounded-2xl bg-black shadow-2xl shadow-black/50 md:max-w-[62vw]"
                onTouchStart={onTouchStart}
                onTouchEnd={onTouchEnd}
                style={{
                  "background-image": state().asset.thumbhash
                    ? `url(${placeholder(state().asset.thumbhash!)})`
                    : undefined,
                  "background-size": "cover",
                  "background-position": "center",
                }}
              >
                <Show
                  when={state().asset.type === "VIDEO" ? state().asset : undefined}
                  keyed
                  fallback={
                    <Show when={state().asset} keyed>
                      {(asset) => (
                        <img
                          class={[
                            "size-full bg-black object-contain transition-opacity duration-300",
                            ready() ? "opacity-100" : "opacity-0",
                          ]}
                          src={mediaUrl(asset.id, "preview", undefined, asset.thumbhash)}
                          alt=""
                          draggable="false"
                          onLoad={() => setReady(true)}
                          onError={() => setReady(true)}
                        />
                      )}
                    </Show>
                  }
                >
                  {(asset) => (
                    <video
                      ref={(element) => (video = element)}
                      class="size-full bg-black object-contain"
                      src={playbackUrl(asset.id)}
                      poster={mediaUrl(asset.id, "preview", undefined, asset.thumbhash)}
                      muted={muted()}
                      playsinline
                      onLoadedData={() => setReady(true)}
                      onTimeUpdate={(event) => {
                        const { currentTime, duration } = event.currentTarget;
                        if (duration) setProgress(currentTime / duration);
                      }}
                      onEnded={() => {
                        setProgress(1);
                        advance();
                      }}
                    />
                  )}
                </Show>

                <div class="pointer-events-none absolute inset-x-0 top-0 flex items-start justify-between gap-3 bg-gradient-to-b from-black/55 to-transparent p-4 pb-12">
                  <div class="min-w-0 text-sm font-medium drop-shadow">
                    <p>{fullDate(state().asset.localDateTime)}</p>
                    <p class="truncate text-white/80">
                      {[info()?.exifInfo?.city, info()?.exifInfo?.country].filter(Boolean).join(", ")}
                    </p>
                    <Show when={birthdayAge(state().memory, state().asset.localDateTime)}>
                      {(age) => (
                        <p class="mt-1.5">
                          <span class="whitespace-nowrap rounded-md bg-lavender px-1.5 py-0.5 text-ink">{age()}</span>
                        </p>
                      )}
                    </Show>
                  </div>
                  <div class="pointer-events-auto relative flex shrink-0 items-center">
                    <button
                      class="btn-quiet size-10 px-0 text-white hover:bg-white/15"
                      aria-label={state().memory.isSaved ? "Unfavorite" : "Favorite"}
                      aria-pressed={state().memory.isSaved ? "true" : "false"}
                      onClick={toggleSaved}
                    >
                      <Show when={state().memory.isSaved} fallback={<IconHeart class="size-5.5" />}>
                        <IconHeartFilled class="size-5.5" />
                      </Show>
                    </button>
                    <button
                      class="btn-quiet size-10 px-0 text-white hover:bg-white/15"
                      aria-label="More"
                      aria-expanded={menu() ? "true" : "false"}
                      onClick={() => setMenu((value) => !value)}
                    >
                      <IconDots class="size-5" />
                    </button>
                    <Show when={menu()}>
                      <div class="fixed inset-0 z-10" onClick={() => setMenu(false)} />
                      <div class="surface absolute right-0 top-11 z-20 w-60 overflow-hidden py-1.5 text-[15px] text-ink shadow-xl dark:text-snow">
                        <button
                          class="flex w-full items-center gap-3 px-4 py-2.5 text-left hover:bg-well dark:hover:bg-panel-raised"
                          onClick={removeMemory}
                        >
                          <IconCardsOff class="size-5 muted" />
                          Remove memory
                        </button>
                        <button
                          class="flex w-full items-center gap-3 px-4 py-2.5 text-left hover:bg-well dark:hover:bg-panel-raised"
                          onClick={removePhoto}
                        >
                          <IconPhotoMinus class="size-5 muted" />
                          Remove photo from this memory
                        </button>
                      </div>
                    </Show>
                  </div>
                </div>

                <a
                  class="btn-quiet absolute bottom-3 right-3 size-10 px-0 text-white hover:bg-white/15"
                  href={`/photos/${state().asset.id}`}
                  aria-label="View in timeline"
                  title="View in timeline"
                >
                  <IconPhotoSearch class="size-5" />
                </a>

                <Show when={hrefs().previous}>
                  <button
                    class="absolute left-3 top-1/2 grid size-11 -translate-y-1/2 place-items-center rounded-full bg-black/30 text-white backdrop-blur transition hover:bg-black/50 max-md:hidden"
                    aria-label="Previous"
                    onClick={() => go(hrefs().previous)}
                  >
                    <IconChevronLeft class="size-6" />
                  </button>
                </Show>
                <Show when={hrefs().next}>
                  <button
                    class="absolute right-3 top-1/2 grid size-11 -translate-y-1/2 place-items-center rounded-full bg-black/30 text-white backdrop-blur transition hover:bg-black/50 max-md:hidden"
                    aria-label="Next"
                    onClick={() => go(hrefs().next)}
                  >
                    <IconChevronRight class="size-6" />
                  </button>
                </Show>
              </div>
              <Beside memory={state().next} label="Up next" href={hrefs().nextMemory} align="right" />
            </div>

            <div class="flex justify-center pb-2">
              <button
                class="btn-quiet size-10 px-0 text-white/80 hover:bg-white/10"
                aria-label="Show gallery"
                onClick={() => gallery.scrollIntoView({ behavior: "smooth" })}
              >
                <IconChevronDown class="size-5" />
              </button>
            </div>
          </>
        )}
      </Show>
      <div ref={gallery} />
    </section>
  );

  return (
    <>
      <Title>{`${current() ? memoryTitle(current()!.memory) : "Memory"} · Imora`}</Title>
      <Show when={user()}>
        {(user) => (
          <>
            <div class="stage">
              <ResultsGrid
                assets={tiles()}
                loading={false}
                hasMore={false}
                onMore={() => {}}
                header={
                  <>
                    {Story}
                    <div class="px-3 pb-3 pt-6 sm:px-7">
                      <h2 class="display text-2xl">In this memory</h2>
                    </div>
                  </>
                }
                selection={picked.selection}
                onOpen={open}
                controller={(bound) => (grid = bound)}
              />
            </div>
            <SelectionBar count={picked.count()} onClear={picked.clear}>
              <button class="btn-quiet" onClick={() => setPicking(true)}>
                <IconAlbum class="size-4.5" />
                <span class="hidden sm:inline">Add to album</span>
              </button>
              <button class="btn-quiet" onClick={() => setSharing(picked.ids())}>
                <IconLink class="size-4.5" />
                <span class="hidden sm:inline">Share</span>
              </button>
              <button class="btn-quiet" onClick={download}>
                <IconDownload class="size-4.5" />
                <span class="hidden sm:inline">Download</span>
              </button>
            </SelectionBar>
            <LinkDialog
              open={!!sharing()}
              title={`Share ${sharing()?.length ?? 0} ${sharing()?.length === 1 ? "photo" : "photos"}`}
              onClose={() => setSharing(undefined)}
              onSave={async (options) => {
                const link = await sharedLinks.createForAssets(sharing() ?? [], options);
                picked.clear();
                return link;
              }}
            />
            <AlbumPicker
              userId={user().id}
              open={picking()}
              onClose={() => setPicking(false)}
              onPick={addTo}
              onCreate={async (name) => {
                setPicking(false);
                const album = await albums.create(name, picked.ids());
                picked.clear();
                navigate(`/albums/${album.id}`);
              }}
            />
            <Show when={params.assetId}>
              {(id) => (
                <Viewer
                  id={id()}
                  me={user()}
                  neighbor={neighbor}
                  onNavigate={(next) => navigate(viewerUrl(next), { replace: true })}
                  onClose={(last) => {
                    if (opened) {
                      opened = false;
                      history.back();
                    } else navigate(storyUrl(), { replace: true });
                    requestAnimationFrame(() => grid?.reveal(last));
                  }}
                  // memories only hold timeline photos, archiving or trashing takes them out.
                  leaves={(change) => change !== "unarchive"}
                  onRemoved={hideAssets}
                />
              )}
            </Show>
          </>
        )}
      </Show>
    </>
  );
}
