import { Show } from "solid-js";
import IconCake from "~icons/tabler/cake";
import IconHeart from "~icons/tabler/heart-filled";

import { placeholder } from "../timeline/Timeline";
import { mediaUrl } from "../viewer/api";
import { preferences, type Memory } from "./api";
import { confetti } from "./confetti";
import { isBirthday, memorySubtitle, memoryTitle } from "./format";

// gallery's `?isSaved=true`, carried between the memories list and the viewer when only favorites show.
const savedInUrl = () => new URLSearchParams(window.location.search).get("isSaved") === "true";

/** the memories list, keeping gallery's `isSaved` param. */
export const memoriesHref = () => (savedInUrl() ? "/memories?isSaved=true" : "/memories");

export const memoryHref = (memory: Memory, assetId = memory.assets[0]?.id) =>
  `/memories/${memory.id}?${new URLSearchParams({
    assetId,
    ...((savedInUrl() || preferences().onlyFavorites) && { isSaved: "true" }),
  })}`;

/** a memory's cover with its title, the card of the memories page and the explore row. */
export default function MemoryCard(props: { memory: Memory; class?: string }) {
  const cover = () => props.memory.assets[0];
  let cake: HTMLSpanElement | undefined;
  return (
    <a
      class={[
        "group relative block overflow-hidden rounded-2xl bg-well shadow-sm ring-1 ring-black/5 dark:(bg-panel-raised ring-white/8)",
        props.class,
      ]}
      href={memoryHref(props.memory)}
      onMouseEnter={() => {
        if (cake) confetti(cake, { amount: 40, x: [-0.25, 1], y: [0.25, 0.9], size: 7, duration: 1500, fall: "50px" });
      }}
      style={{
        "background-image": cover()?.thumbhash ? `url(${placeholder(cover()!.thumbhash!)})` : undefined,
        "background-size": "cover",
      }}
    >
      <img
        class="size-full object-cover transition duration-500 group-hover:scale-105"
        src={mediaUrl(cover().id, "preview", undefined, cover().thumbhash)}
        alt=""
        loading="lazy"
        draggable="false"
      />
      <span class="absolute inset-0 bg-gradient-to-t from-black/60 via-black/5 to-transparent transition group-hover:bg-black/10" />
      <Show when={props.memory.isSaved}>
        <IconHeart class="absolute left-3 top-3 size-6 text-white drop-shadow" aria-label="Favorite" />
      </Show>
      <span class="absolute inset-x-4 bottom-3 text-white">
        <span class="flex items-center gap-2 text-lg font-semibold leading-tight drop-shadow-sm max-sm:text-[15px]">
          <Show when={isBirthday(props.memory)}>
            <span class="relative shrink-0">
              <IconCake class="memory-cake block size-[1.15em] transition-colors group-hover:text-lavender" />
              <span ref={cake} class="absolute left-1/2 top-1/2" />
            </span>
          </Show>
          <span class="min-w-0 break-words">{memoryTitle(props.memory)}</span>
        </span>
        <Show when={memorySubtitle(props.memory)}>
          <span class="mt-0.5 block text-[13px] text-white/80 max-sm:text-xs">{memorySubtitle(props.memory)}</span>
        </Show>
      </span>
    </a>
  );
}
