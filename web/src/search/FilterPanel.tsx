// the filter sheet of the search page. what it offers comes from the server's filter suggestions,
// each list narrowed by every other active filter, so no choice ever leads to an empty page.

import { Portal } from "@solidjs/web";
import { createEffect, createSignal, For, Show } from "solid-js";
import IconStar from "~icons/tabler/star-filled";
import IconX from "~icons/tabler/x";

import { personThumbnailUrl } from "../viewer/api";
import { type Filters, search, type SearchTerms } from "./api";

type Props = {
  open: boolean;
  terms: SearchTerms;
  filters?: Filters;
  onChange: (terms: SearchTerms) => void;
  onClose: () => void;
};

function Section(props: { title: string; children: import("@solidjs/web").JSX.Element }) {
  return (
    <section class="border-b border-hairline py-5 last:border-0 dark:border-hairline-dark">
      <h3 class="mb-3 text-[13px] font-semibold uppercase tracking-wide muted">{props.title}</h3>
      {props.children}
    </section>
  );
}

function Toggle(props: { label: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <label class="flex cursor-pointer items-center justify-between gap-3 py-1.5 text-[15px]">
      {props.label}
      <input
        type="checkbox"
        class="size-5 accent-grape dark:accent-wisteria"
        checked={props.checked}
        onChange={(event) => props.onChange(event.currentTarget.checked)}
      />
    </label>
  );
}

/** a select whose first option clears the filter. */
function Choice(props: { label: string; value?: string; options: string[]; onChange: (value?: string) => void }) {
  return (
    <label class="block">
      <span class="mb-1.5 block text-[13px] muted">{props.label}</span>
      <select
        class="field py-2.5"
        value={props.value ?? ""}
        onChange={(event) => props.onChange(event.currentTarget.value || undefined)}
      >
        <option value="">Any</option>
        <For each={props.options}>{(option) => <option value={option}>{option}</option>}</For>
      </select>
    </label>
  );
}

const day = (iso?: string) => iso?.slice(0, 10) ?? "";

export default function FilterPanel(props: Props) {
  let dialog!: HTMLDialogElement;
  const [cities, setCities] = createSignal<string[]>([]);
  const [models, setModels] = createSignal<string[]>([]);
  const set = (changes: SearchTerms) => props.onChange({ ...props.terms, ...changes });

  createEffect(
    () => props.open,
    (open) => {
      if (open && !dialog.open) dialog.showModal();
      if (!open && dialog.open) dialog.close();
    },
  );

  // the smart facets list cities and models themselves, the other lists ask per country and make.
  createEffect(
    () => [props.open, props.terms, props.filters] as const,
    ([open, terms, filters]) => {
      if (!open) return;
      if (filters?.cities) setCities(filters.cities);
      else if (terms.country)
        search.suggestions("city", { ...terms, city: undefined }).then(setCities, () => setCities([]));
      else setCities([]);
      if (filters?.cameraModels) setModels(filters.cameraModels);
      else if (terms.make)
        search.suggestions("camera-model", { ...terms, model: undefined }).then(setModels, () => setModels([]));
      else setModels([]);
    },
  );

  const togglePerson = (id: string) => {
    const current = props.terms.personIds ?? [];
    set({ personIds: current.includes(id) ? current.filter((p) => p !== id) : [...current, id] });
  };
  const toggleTag = (id: string) => {
    const current = props.terms.tagIds ?? [];
    set({ tagIds: current.includes(id) ? current.filter((t) => t !== id) : [...current, id] });
  };

  return (
    <Portal>
      <dialog
        ref={dialog}
        class="m-0 ml-auto h-dvh max-h-dvh w-full max-w-sm overflow-hidden bg-card p-0 text-ink shadow-2xl shadow-black/20 backdrop:(bg-black/30 backdrop-blur-[2px]) dark:(bg-panel text-snow shadow-black/60)"
        onClose={() => props.open && props.onClose()}
        onClick={(event) => event.target === dialog && props.onClose()}
      >
        <div class="flex h-full flex-col">
          <header class="flex items-center justify-between gap-4 border-b border-hairline px-5 py-4 dark:border-hairline-dark">
            <div>
              <h2 class="display text-xl">Filters</h2>
              <Show when={props.filters?.total !== undefined}>
                <p class="text-[13px] muted">{props.filters!.total} matching photos</p>
              </Show>
            </div>
            <button class="btn-quiet -mr-2 size-9 px-0" aria-label="Close" onClick={() => props.onClose()}>
              <IconX class="size-5" />
            </button>
          </header>

          <div class="min-h-0 flex-1 overflow-y-auto px-5">
            <Show when={props.filters} fallback={<p class="py-10 text-center text-sm muted">Loading filters…</p>}>
              {(filters) => (
                <>
                  <Show when={filters().people.length}>
                    <Section title="People">
                      <div class="grid grid-cols-4 gap-3">
                        <For each={filters().people}>
                          {(person) => {
                            const selected = () => props.terms.personIds?.includes(person.id) ?? false;
                            return (
                              <button
                                type="button"
                                class="flex flex-col items-center gap-1.5 text-center"
                                aria-pressed={selected() ? "true" : "false"}
                                onClick={() => togglePerson(person.id)}
                              >
                                <img
                                  class={[
                                    "size-14 rounded-full bg-well object-cover transition dark:bg-panel-raised",
                                    selected()
                                      ? "ring-3 ring-grape dark:ring-wisteria"
                                      : "opacity-85 hover:opacity-100",
                                  ]}
                                  src={personThumbnailUrl(person.primaryProfile?.id ?? person.id)}
                                  alt=""
                                  loading="lazy"
                                  draggable="false"
                                />
                                <span class="w-full truncate text-xs">{person.name}</span>
                              </button>
                            );
                          }}
                        </For>
                      </div>
                    </Section>
                  </Show>

                  <Section title="Location">
                    <div class="grid gap-3">
                      <Choice
                        label="Country"
                        value={props.terms.country}
                        options={filters().countries}
                        onChange={(country) => set({ country, state: undefined, city: undefined })}
                      />
                      <Show when={props.terms.country && cities().length}>
                        <Choice
                          label="City"
                          value={props.terms.city}
                          options={cities()}
                          onChange={(city) => set({ city })}
                        />
                      </Show>
                    </div>
                  </Section>

                  <Section title="Camera">
                    <div class="grid gap-3">
                      <Choice
                        label="Make"
                        value={props.terms.make}
                        options={filters().cameraMakes}
                        onChange={(make) => set({ make, model: undefined })}
                      />
                      <Show when={props.terms.make && models().length}>
                        <Choice
                          label="Model"
                          value={props.terms.model}
                          options={models()}
                          onChange={(model) => set({ model })}
                        />
                      </Show>
                    </div>
                  </Section>

                  <Section title="Date taken">
                    <div class="grid grid-cols-2 gap-3">
                      <label class="block">
                        <span class="mb-1.5 block text-[13px] muted">From</span>
                        <input
                          type="date"
                          class="field py-2.5"
                          value={day(props.terms.takenAfter)}
                          onChange={(event) =>
                            set({
                              takenAfter: event.currentTarget.value
                                ? `${event.currentTarget.value}T00:00:00.000Z`
                                : undefined,
                            })
                          }
                        />
                      </label>
                      <label class="block">
                        <span class="mb-1.5 block text-[13px] muted">To</span>
                        <input
                          type="date"
                          class="field py-2.5"
                          value={day(props.terms.takenBefore)}
                          onChange={(event) =>
                            set({
                              takenBefore: event.currentTarget.value
                                ? `${event.currentTarget.value}T23:59:59.999Z`
                                : undefined,
                            })
                          }
                        />
                      </label>
                    </div>
                  </Section>

                  <Section title="Media">
                    <div class="flex rounded-full bg-well p-1 dark:bg-panel-raised">
                      <For
                        each={
                          [
                            ["", "All"],
                            ["IMAGE", "Photos"],
                            ["VIDEO", "Videos"],
                          ] as const
                        }
                      >
                        {(option) => (
                          <button
                            type="button"
                            class={[
                              "flex-1 rounded-full py-1.5 text-sm font-medium transition",
                              (props.terms.type ?? "") === option[0]
                                ? "bg-card shadow-sm dark:bg-panel"
                                : "muted hover:text-ink dark:hover:text-snow",
                            ]}
                            onClick={() => set({ type: (option[0] || undefined) as SearchTerms["type"] })}
                          >
                            {option[1]}
                          </button>
                        )}
                      </For>
                    </div>
                  </Section>

                  <Show when={filters().ratings.length}>
                    <Section title="Rating">
                      <div class="flex gap-1">
                        <For each={[1, 2, 3, 4, 5]}>
                          {(stars) => (
                            <button
                              type="button"
                              class={[
                                "grid size-10 place-items-center rounded-full transition hover:bg-well dark:hover:bg-panel-raised",
                                (props.terms.rating ?? 0) >= stars ? "text-amber-500" : "faint",
                              ]}
                              aria-label={`${stars} stars and up`}
                              onClick={() => set({ rating: props.terms.rating === stars ? undefined : stars })}
                            >
                              <IconStar class="size-5.5" />
                            </button>
                          )}
                        </For>
                      </div>
                    </Section>
                  </Show>

                  <Show when={filters().tags.length}>
                    <Section title="Tags">
                      <div class="flex flex-wrap gap-2">
                        <For each={filters().tags}>
                          {(tag) => (
                            <button
                              type="button"
                              class={[
                                "rounded-full px-3 py-1 text-sm transition",
                                props.terms.tagIds?.includes(tag.id)
                                  ? "bg-grape text-white dark:(bg-wisteria text-ink)"
                                  : "bg-well hover:bg-hairline dark:(bg-panel-raised hover:bg-hairline-dark)",
                              ]}
                              onClick={() => toggleTag(tag.id)}
                            >
                              {tag.value}
                            </button>
                          )}
                        </For>
                      </div>
                    </Section>
                  </Show>

                  <Section title="Show">
                    <Show when={filters().hasFavorites || props.terms.isFavorite}>
                      <Toggle
                        label="Only favorites"
                        checked={!!props.terms.isFavorite}
                        onChange={(on) => set({ isFavorite: on || undefined })}
                      />
                    </Show>
                    <Show when={filters().hasAssetsInAlbum || props.terms.isInAlbum}>
                      <Toggle
                        label="In an album"
                        checked={!!props.terms.isInAlbum}
                        onChange={(on) => set({ isInAlbum: on || undefined, isNotInAlbum: undefined })}
                      />
                    </Show>
                    <Show when={filters().hasAssetsNotInAlbum || props.terms.isNotInAlbum}>
                      <Toggle
                        label="Not in any album"
                        checked={!!props.terms.isNotInAlbum}
                        onChange={(on) => set({ isNotInAlbum: on || undefined, isInAlbum: undefined })}
                      />
                    </Show>
                    <Toggle
                      label="Archived photos"
                      checked={props.terms.visibility === "archive"}
                      onChange={(on) => set({ visibility: on ? "archive" : undefined })}
                    />
                  </Section>
                </>
              )}
            </Show>
          </div>

          <footer class="flex items-center justify-between gap-3 border-t border-hairline px-5 py-4 dark:border-hairline-dark">
            <button
              class="btn-quiet"
              onClick={() => {
                const { query, queryAssetId, originalFileName, description, ocr } = props.terms;
                props.onChange({ query, queryAssetId, originalFileName, description, ocr });
              }}
            >
              Clear filters
            </button>
            <button class="btn-primary px-5 py-2.5" onClick={() => props.onClose()}>
              Done
            </button>
          </footer>
        </div>
      </dialog>
    </Portal>
  );
}
