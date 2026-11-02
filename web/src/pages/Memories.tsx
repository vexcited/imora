import { Title } from "@solidjs/meta";
import { useBeforeLeave } from "@solidjs/router";
import { createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconAdjustments from "~icons/tabler/adjustments-horizontal";
import IconSparkles from "~icons/tabler/sparkles";

import Dialog from "../components/Dialog";
import Toggle from "../components/Toggle";
import {
  hasPreferences,
  loadMemories,
  memoryList,
  memoryTotal,
  preferences,
  rememberListScroll,
  setPreferences,
  takeListScroll,
} from "../memories/api";
import { isUpcoming } from "../memories/format";
import MemoryCard from "../memories/MemoryCard";

export default function Memories() {
  const [error, setError] = createSignal<string>();
  const [settings, setSettings] = createSignal(false);
  const [draft, setDraft] = createSignal(untrack(preferences));

  onSettled(() => {
    const y = takeListScroll();
    loadMemories()
      .then(() => {
        // after the router's own scroll to the top of the new page.
        if (y) requestAnimationFrame(() => requestAnimationFrame(() => window.scrollTo(0, y)));
      })
      .catch((e) => setError((e as Error).message));
  });

  useBeforeLeave((event) => {
    if (typeof event.to === "string" && event.to.startsWith("/memories/")) rememberListScroll(window.scrollY);
  });

  // generated ahead of time and sorted by when they show, the upcoming ones come first.
  const upcoming = () => memoryList()?.filter(isUpcoming).length ?? 0;

  return (
    <>
      <Title>Memories · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex items-end justify-between gap-4">
          <div>
            <h1 class="display text-4xl">Memories</h1>
            <p class="mt-2 text-[15px] muted">
              Moments from your library, brought back.
              <Show when={memoryTotal() !== undefined}> {memoryTotal()!.toLocaleString()} in all.</Show>
            </p>
          </div>
          <button
            class={["btn-quiet relative", hasPreferences() && "text-grape dark:text-wisteria"]}
            aria-label="Filters"
            onClick={() => {
              setDraft(preferences());
              setSettings(true);
            }}
          >
            <IconAdjustments class="size-5" />
            <span class="hidden sm:inline">Filters</span>
            <Show when={hasPreferences()}>
              <span class="absolute right-1.5 top-1.5 size-2 rounded-full bg-grape dark:bg-wisteria" />
            </Show>
          </button>
        </div>

        <Show when={error()}>{(message) => <p class="text-sm text-danger dark:text-danger-dark">{message()}</p>}</Show>

        <Show
          when={memoryList()}
          fallback={
            <Show when={!error()}>
              <div class="grid grid-cols-2 gap-3 md:gap-4 xl:grid-cols-3 2xl:grid-cols-4" aria-busy="true">
                <For each={Array.from({ length: 6 }, (_, index) => index)}>
                  {() => <span class="skeleton block aspect-[3/4] rounded-2xl md:aspect-[4/3] xl:aspect-video" />}
                </For>
              </div>
            </Show>
          }
        >
          {(list) => (
            <Show
              when={list().length}
              fallback={
                <div class="flex flex-col items-center gap-3 py-16 text-center muted">
                  <IconSparkles class="size-10" />
                  <p class="text-[15px]">No memories yet.</p>
                </div>
              }
            >
              <div class="grid grid-cols-2 gap-3 md:grid-cols-2 md:gap-4 xl:grid-cols-3 2xl:grid-cols-4">
                <For each={list()}>
                  {(memory, index) => (
                    <>
                      <Show when={upcoming() && index() === 0}>
                        <h2 class="col-span-full text-sm font-semibold uppercase tracking-wide muted">Upcoming</h2>
                      </Show>
                      <Show when={upcoming() && index() === upcoming()}>
                        <h2 class="col-span-full mt-2 text-sm font-semibold uppercase tracking-wide muted">Current</h2>
                      </Show>
                      <MemoryCard memory={memory} class="aspect-[3/4] md:aspect-[4/3] xl:aspect-video" />
                    </>
                  )}
                </For>
              </div>
            </Show>
          )}
        </Show>
      </div>

      <Dialog
        open={settings()}
        title="Filters"
        onClose={() => setSettings(false)}
        footer={
          <>
            <button class="btn-quiet" onClick={() => setSettings(false)}>
              Cancel
            </button>
            <button
              class="btn-primary"
              onClick={() => {
                setSettings(false);
                setPreferences(draft());
              }}
            >
              Save
            </button>
          </>
        }
      >
        <Toggle
          label="Show upcoming memories"
          hint="Include memories scheduled for the next few days."
          checked={draft().showUpcoming}
          onChange={(showUpcoming) => setDraft({ ...draft(), showUpcoming })}
        />
        <Toggle
          label="Only favorites"
          hint="Show only the memories you marked as favorite."
          checked={draft().onlyFavorites}
          onChange={(onlyFavorites) => setDraft({ ...draft(), onlyFavorites })}
        />
      </Dialog>
    </>
  );
}
