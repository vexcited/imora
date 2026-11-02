// gallery's utilities menu, the tools that tidy a library.

import { Title } from "@solidjs/meta";
import { For } from "solid-js";
import IconCleanup from "~icons/tabler/brush";
import IconDuplicate from "~icons/tabler/copy";
import IconLocation from "~icons/tabler/current-location";
import IconLarge from "~icons/tabler/photo-scan";

const LINKS = [
  { href: "/utilities/cleanup", icon: IconCleanup, label: "Cleanup" },
  { href: "/utilities/duplicates", icon: IconDuplicate, label: "Review duplicates" },
  { href: "/utilities/large-files", icon: IconLarge, label: "Review large files" },
  { href: "/utilities/geolocation", icon: IconLocation, label: "Manage location" },
];

export default function Utilities() {
  return (
    <>
      <Title>Utilities · Imora</Title>
      <div class="mx-auto max-w-2xl px-4 py-8">
        <h1 class="display mb-6 text-2xl">Utilities</h1>
        <div class="list-card pb-3 pt-1">
          <p class="p-4 text-[12px] font-medium muted">Organize your library</p>
          <For each={LINKS}>
            {(link) => (
              <a
                href={link.href}
                class="flex items-center gap-4 px-4 py-3.5 transition hover:bg-black/4 dark:hover:bg-white/6"
              >
                <link.icon class="size-6 text-grape dark:text-wisteria" />
                {link.label}
              </a>
            )}
          </For>
        </div>
      </div>
    </>
  );
}
