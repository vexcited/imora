// the search palette, opened from the header or with `/` and ⌘K. typing looks up people, places,
// albums and tags as you go, enter searches the photos in the chosen mode.

import { useNavigate } from "@solidjs/router";
import { dynamic, Portal } from "@solidjs/web";
import { createEffect, createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconAlbum from "~icons/tabler/library-photo";
import IconClock from "~icons/tabler/clock";
import IconMapPin from "~icons/tabler/map-pin";
import IconSearch from "~icons/tabler/search";
import IconTag from "~icons/tabler/tag";

import { type Album, albums } from "../albums/api";
import { people, type Person } from "../people/api";
import { personThumbnailUrl } from "../viewer/api";
import { type FilterTag, type Place, search, type SearchTerms } from "./api";
import {
  describe,
  forgetSearches,
  MODES,
  recentSearches,
  rememberSearch,
  type SearchMode,
  searchUrl,
  withText,
} from "./terms";

type Item = {
  key: string;
  icon: "person" | "place" | "album" | "tag" | "recent" | "search";
  label: string;
  detail?: string;
  image?: string;
  terms: SearchTerms;
};

const ICONS = {
  person: IconSearch,
  place: IconMapPin,
  album: IconAlbum,
  tag: IconTag,
  recent: IconClock,
  search: IconSearch,
};

const MODE_KEY = "imora.search.mode";

function savedMode(): SearchMode {
  try {
    const mode = localStorage.getItem(MODE_KEY);
    return MODES.some((m) => m.id === mode) ? (mode as SearchMode) : "smart";
  } catch {
    return "smart";
  }
}

export function SearchTrigger(props: { onOpen: () => void }) {
  return (
    <button
      type="button"
      class="flex h-9 min-w-9 items-center gap-2 rounded-full bg-black/5 px-2.5 text-[13px] muted transition hover:bg-black/8 sm:w-56 sm:px-3.5 dark:(bg-white/8 hover:bg-white/12)"
      onClick={() => props.onOpen()}
      aria-label="Search"
    >
      <IconSearch class="size-4 shrink-0" />
      <span class="hidden flex-1 text-left sm:inline">Search photos</span>
      <kbd class="hidden rounded-md border border-hairline px-1.5 text-[11px] font-medium sm:inline dark:border-hairline-dark">
        /
      </kbd>
    </button>
  );
}

export default function SearchPalette(props: { open: boolean; onClose: () => void; initial?: SearchTerms }) {
  let dialog!: HTMLDialogElement;
  let input!: HTMLInputElement;
  const navigate = useNavigate();
  const [text, setText] = createSignal("");
  const [mode, setMode] = createSignal<SearchMode>(savedMode());
  const [active, setActive] = createSignal(0);
  const [found, setFound] = createSignal<{ people: Person[]; places: Place[] }>({ people: [], places: [] });
  const [albumList, setAlbumList] = createSignal<Album[]>([]);
  const [tagList, setTagList] = createSignal<FilterTag[]>([]);
  const [recent, setRecent] = createSignal<SearchTerms[]>([]);

  createEffect(
    () => props.open,
    (open) => {
      if (open && !dialog.open) {
        dialog.showModal();
        setText("");
        setActive(0);
        setRecent(recentSearches());
        albums.list().then(setAlbumList, () => setAlbumList([]));
        search.tags().then(setTagList, () => setTagList([]));
        queueMicrotask(() => input.focus());
      }
      if (!open && dialog.open) dialog.close();
    },
  );

  // people and places are looked up on the server, a moment after typing stops.
  createEffect(
    () => [props.open, text().trim()] as const,
    ([open, value]) => {
      if (!open || value.length < 2) {
        setFound({ people: [], places: [] });
        return;
      }
      const timer = setTimeout(async () => {
        const [foundPeople, places] = await Promise.all([
          people.search(value).catch(() => [] as Person[]),
          search.places(value).catch(() => [] as Place[]),
        ]);
        if (text().trim() === value) setFound({ people: foundPeople.slice(0, 4), places: places.slice(0, 3) });
      }, 180);
      return () => clearTimeout(timer);
    },
  );

  const items = createMemo<Item[]>(() => {
    const value = text().trim();
    const lower = value.toLowerCase();
    if (!value) {
      return recent().map((terms, i) => ({ key: `recent:${i}`, icon: "recent", label: describe(terms), terms }));
    }
    const current = MODES.find((m) => m.id === mode())!;
    const list: Item[] = [
      {
        key: "search",
        icon: "search",
        label: value,
        detail: current.label === "Smart" ? "Search photos" : `Search by ${current.label.toLowerCase()}`,
        terms: withText({}, mode(), value),
      },
    ];
    for (const person of found().people) {
      list.push({
        key: `person:${person.id}`,
        icon: "person",
        label: person.name,
        detail: "Person",
        image: personThumbnailUrl(person.id),
        terms: { personIds: [person.filterId ?? person.id] },
      });
    }
    for (const place of found().places) {
      list.push({
        key: `place:${place.name}:${place.latitude}`,
        icon: "place",
        label: place.name,
        detail: [place.admin1name, place.admin2name].filter(Boolean).join(", ") || "Place",
        terms: { city: place.name },
      });
    }
    for (const album of albumList()
      .filter((a) => a.albumName.toLowerCase().includes(lower))
      .slice(0, 3)) {
      list.push({
        key: `album:${album.id}`,
        icon: "album",
        label: album.albumName,
        detail: `${album.assetCount} items`,
        terms: { albumIds: [album.id] },
      });
    }
    for (const tag of tagList()
      .filter((t) => t.value.toLowerCase().includes(lower))
      .slice(0, 3)) {
      list.push({ key: `tag:${tag.id}`, icon: "tag", label: tag.value, detail: "Tag", terms: { tagIds: [tag.id] } });
    }
    return list;
  });

  const go = (item: Item) => {
    // albums open as albums, everything else as a search.
    if (item.icon === "album") {
      props.onClose();
      navigate(`/albums/${item.terms.albumIds![0]}`);
      return;
    }
    rememberSearch(item.terms);
    props.onClose();
    navigate(searchUrl(item.terms));
  };

  const pickMode = (next: SearchMode) => {
    setMode(next);
    try {
      localStorage.setItem(MODE_KEY, next);
    } catch {
      // the mode is then only kept until reload.
    }
    input.focus();
  };

  const onKey = (event: KeyboardEvent) => {
    const count = items().length;
    if (event.key === "ArrowDown" && count) {
      event.preventDefault();
      setActive((i) => (i + 1) % count);
    } else if (event.key === "ArrowUp" && count) {
      event.preventDefault();
      setActive((i) => (i - 1 + count) % count);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const item = items()[Math.min(active(), count - 1)];
      if (item) go(item);
    } else if (event.key === "Tab") {
      event.preventDefault();
      const index = MODES.findIndex((m) => m.id === mode());
      pickMode(MODES[(index + (event.shiftKey ? MODES.length - 1 : 1)) % MODES.length].id);
    }
  };

  const Icon = (props: { item: Item }) => {
    const Glyph = dynamic(() => ICONS[props.item.icon]);
    return (
      <span class="grid size-9 shrink-0 place-items-center overflow-hidden rounded-full bg-well dark:bg-panel-raised">
        <Show when={props.item.image} fallback={<Glyph class="size-4.5 muted" />}>
          {(image) => <img class="size-full object-cover" src={image()} alt="" draggable="false" />}
        </Show>
      </span>
    );
  };

  return (
    <Portal>
      <dialog
        ref={dialog}
        class="surface mx-auto mb-auto mt-[12vh] w-[calc(100%-2rem)] max-w-xl overflow-hidden p-0 text-ink shadow-2xl shadow-black/25 backdrop:(bg-black/35 backdrop-blur-sm) dark:(text-snow shadow-black/60)"
        onClose={() => props.open && props.onClose()}
        onClick={(event) => event.target === dialog && props.onClose()}
      >
        <div class="flex items-center gap-3 border-b border-hairline px-5 dark:border-hairline-dark">
          <IconSearch class="size-5 shrink-0 muted" />
          <input
            ref={input}
            class="h-14 min-w-0 flex-1 bg-transparent text-[17px] outline-none placeholder:text-graphite"
            placeholder={MODES.find((m) => m.id === mode())!.hint}
            value={text()}
            onInput={(event) => {
              setText(event.currentTarget.value);
              setActive(0);
            }}
            onKeyDown={onKey}
            aria-label="Search"
            autocomplete="off"
            spellcheck={false}
          />
        </div>
        <div
          class="flex gap-1 overflow-x-auto border-b border-hairline px-3 py-2 dark:border-hairline-dark"
          role="tablist"
        >
          <For each={MODES}>
            {(item) => (
              <button
                type="button"
                role="tab"
                aria-selected={mode() === item.id ? "true" : "false"}
                class={[
                  "whitespace-nowrap rounded-full px-3 py-1 text-[13px] font-medium transition",
                  mode() === item.id
                    ? "bg-amethyst/12 text-grape dark:(bg-wisteria/15 text-wisteria)"
                    : "muted hover:text-ink dark:hover:text-snow",
                ]}
                onClick={() => pickMode(item.id)}
              >
                {item.label}
              </button>
            )}
          </For>
        </div>

        <div class="max-h-[50vh] overflow-y-auto p-2">
          <Show
            when={items().length}
            fallback={
              <p class="px-3 py-8 text-center text-sm muted">
                Search by what is in a photo, a person, a place, an album or a tag.
              </p>
            }
          >
            <Show when={!text().trim()}>
              <div class="flex items-center justify-between px-3 pb-1 pt-2">
                <span class="text-xs font-semibold uppercase tracking-wide muted">Recent</span>
                <button
                  class="text-xs font-medium text-grape dark:text-wisteria"
                  onClick={() => {
                    forgetSearches();
                    setRecent([]);
                  }}
                >
                  Clear
                </button>
              </div>
            </Show>
            <For each={items()} keyed={(item) => item.key}>
              {(item, index) => (
                <button
                  type="button"
                  class={["menu-item", { "bg-well dark:bg-panel-raised": active() === index() }]}
                  onMouseEnter={() => setActive(index())}
                  onClick={() => go(item())}
                >
                  <Icon item={item()} />
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-[15px]">{item().label}</span>
                    <Show when={item().detail}>
                      <span class="block truncate text-xs muted">{item().detail}</span>
                    </Show>
                  </span>
                </button>
              )}
            </For>
          </Show>
        </div>
        <footer class="hidden items-center gap-4 border-t border-hairline px-5 py-2.5 text-xs muted sm:flex dark:border-hairline-dark">
          <span>↑↓ to move</span>
          <span>↵ to search</span>
          <span>tab to change mode</span>
          <span class="ml-auto">esc to close</span>
        </footer>
      </dialog>
    </Portal>
  );
}

/** opens the palette on `/` or ⌘K anywhere outside a text field. */
export function usePaletteShortcut(open: () => void) {
  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing = target?.closest("input, textarea, select, [contenteditable=true]");
      if ((event.key === "k" && (event.metaKey || event.ctrlKey)) || (event.key === "/" && !typing)) {
        event.preventDefault();
        open();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
}
