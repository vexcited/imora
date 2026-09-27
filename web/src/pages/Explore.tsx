import { Title } from "@solidjs/meta";
import { dynamic } from "@solidjs/web";
import { createSignal, For, onSettled, Show } from "solid-js";
import IconAlbumOff from "~icons/tabler/library-minus";
import IconArchive from "~icons/tabler/archive";
import IconChevronRight from "~icons/tabler/chevron-right";
import IconHeart from "~icons/tabler/heart";
import IconSearch from "~icons/tabler/search";
import IconVideo from "~icons/tabler/video";

import Spinner from "../components/Spinner";
import { loadMemories, memoryList } from "../memories/api";
import MemoryCard from "../memories/MemoryCard";
import { displayName, people, personThumbnail, type Person } from "../people/api";
import { type ExploreSection, search, type SearchTerms } from "../search/api";
import { searchUrl } from "../search/terms";
import { placeholder } from "../timeline/Timeline";
import { thumbnailUrl } from "../timeline/api";

function SectionHeader(props: { title: string; href?: string }) {
  return (
    <div class="mb-4 flex items-end justify-between gap-4">
      <h2 class="display text-[22px]">{props.title}</h2>
      <Show when={props.href}>
        <a class="btn-quiet -mr-3" href={props.href}>
          View all
          <IconChevronRight class="size-4" />
        </a>
      </Show>
    </div>
  );
}

/** a photo tile with a caption over its bottom edge. */
export function CaptionedPhoto(props: {
  href: string;
  asset: { id: string; thumbhash: string | null };
  caption: string;
}) {
  return (
    <a
      class="group relative block aspect-square overflow-hidden rounded-2xl bg-well dark:bg-panel-raised"
      href={props.href}
      style={{
        "background-image": props.asset.thumbhash ? `url(${placeholder(props.asset.thumbhash)})` : undefined,
        "background-size": "cover",
      }}
    >
      <img
        class="size-full object-cover transition duration-300 group-hover:scale-105"
        src={thumbnailUrl(props.asset)}
        alt=""
        loading="lazy"
        draggable="false"
      />
      <span class="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/65 to-transparent px-3 pb-2.5 pt-8 text-[15px] font-semibold text-white">
        {props.caption}
      </span>
    </a>
  );
}

const QUICK: { label: string; icon: typeof IconHeart; terms: SearchTerms }[] = [
  { label: "Favorites", icon: IconHeart, terms: { isFavorite: true } },
  { label: "Videos", icon: IconVideo, terms: { type: "VIDEO" } },
  { label: "Not in any album", icon: IconAlbumOff, terms: { isNotInAlbum: true } },
  { label: "Archive", icon: IconArchive, terms: { visibility: "archive" } },
];

export default function Explore() {
  const [sections, setSections] = createSignal<ExploreSection[]>();
  const [faces, setFaces] = createSignal<Person[]>([]);
  const [error, setError] = createSignal<string>();

  onSettled(() => {
    search.explore().then(setSections, (e) => setError((e as Error).message));
    loadMemories().catch(() => {});
    people.list({ size: 12 }).then(
      (page) => setFaces(page.people.filter((p) => !p.isHidden && p.name)),
      () => setFaces([]),
    );
  });

  const places = () => sections()?.find((s) => s.fieldName === "exifInfo.city")?.items ?? [];
  const recent = () => sections()?.find((s) => s.fieldName === "createdAt")?.items ?? [];

  return (
    <>
      <Title>Explore · Imora</Title>
      <div class="flex flex-col gap-12">
        <div>
          <h1 class="display text-4xl">Explore</h1>
          <p class="mt-2 text-[15px] muted">The people, places and moments across your library.</p>
        </div>

        <div class="flex flex-wrap gap-2">
          <For each={QUICK}>
            {(quick) => {
              const Icon = dynamic(() => quick.icon);
              return (
                <a
                  class="inline-flex items-center gap-2 rounded-full bg-card px-4 py-2 text-sm font-medium shadow-sm ring-1 ring-black/5 transition hover:ring-amethyst/40 dark:(bg-panel ring-white/8)"
                  href={searchUrl(quick.terms)}
                >
                  <Icon class="size-4 text-grape dark:text-wisteria" />
                  {quick.label}
                </a>
              );
            }}
          </For>
        </div>

        <Show when={error()}>{(message) => <p class="text-sm text-danger dark:text-danger-dark">{message()}</p>}</Show>

        <Show when={faces().length}>
          <section>
            <SectionHeader title="People" href="/people" />
            <div class="grid grid-cols-4 gap-x-4 gap-y-5 sm:grid-cols-6 lg:grid-cols-8">
              <For each={faces().slice(0, 8)}>
                {(person) => (
                  <a class="group flex flex-col items-center gap-2 text-center" href={`/people/${person.id}`}>
                    <span class="block aspect-square w-full overflow-hidden rounded-full bg-well ring-1 ring-black/5 transition group-hover:ring-4 group-hover:ring-amethyst/30 dark:(bg-panel-raised ring-white/8)">
                      <img
                        class="size-full object-cover"
                        src={personThumbnail(person)}
                        alt=""
                        loading="lazy"
                        draggable="false"
                      />
                    </span>
                    <span class="w-full truncate text-[13px] font-medium">{displayName(person)}</span>
                  </a>
                )}
              </For>
            </div>
          </section>
        </Show>

        <Show
          when={sections()}
          fallback={
            <div class="grid h-40 place-items-center">
              <Spinner />
            </div>
          }
        >
          <Show when={places().length}>
            <section>
              <SectionHeader title="Places" href="/places" />
              <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
                <For each={places()}>
                  {(item) => (
                    <CaptionedPhoto href={searchUrl({ city: item.value })} asset={item.data} caption={item.value} />
                  )}
                </For>
              </div>
            </section>
          </Show>

          <Show when={memoryList()?.length}>
            <section>
              <SectionHeader title="Memories" href="/memories" />
              <div class="flex snap-x snap-mandatory gap-3 overflow-x-auto pb-2 [scrollbar-width:none]">
                <For each={memoryList()!.slice(0, 12)}>
                  {(memory) => (
                    <MemoryCard memory={memory} class="aspect-[3/4] w-40 shrink-0 snap-start sm:w-52 lg:w-60" />
                  )}
                </For>
              </div>
            </section>
          </Show>

          <Show when={recent().length}>
            <section>
              <SectionHeader title="Recently added" href="/recently-added" />
              <div class="grid grid-cols-3 gap-1.5 sm:grid-cols-6">
                <For each={recent()}>
                  {(item) => (
                    <a
                      class="block aspect-square overflow-hidden rounded-xl bg-well dark:bg-panel-raised"
                      href={`/recently-added/photos/${item.data.id}`}
                    >
                      <img
                        class="size-full object-cover"
                        src={thumbnailUrl(item.data)}
                        alt=""
                        loading="lazy"
                        draggable="false"
                      />
                    </a>
                  )}
                </For>
              </div>
            </section>
          </Show>

          <Show when={!places().length && !recent().length && !faces().length && !memoryList()?.length}>
            <div class="flex flex-col items-center gap-3 py-16 text-center muted">
              <IconSearch class="size-10" />
              <p class="text-[15px]">Nothing to explore yet, places and people show up as your library grows.</p>
            </div>
          </Show>
        </Show>
      </div>
    </>
  );
}
