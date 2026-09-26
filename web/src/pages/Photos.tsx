import { Title } from "@solidjs/meta";
import { createMemo } from "solid-js";
import IconPhoto from "~icons/tabler/photo-heart";

import { getMe } from "../queries";

function greeting() {
  const hour = new Date().getHours();
  if (hour < 5) return "Good evening";
  if (hour < 12) return "Good morning";
  if (hour < 18) return "Good afternoon";
  return "Good evening";
}

export default function Photos() {
  const user = createMemo(() => getMe());

  return (
    <section class="flex flex-col items-center py-24 text-center">
      <Title>Photos · Imora</Title>
      <span class="grid size-20 place-items-center rounded-[26px] bg-amethyst/12 text-grape dark:(bg-wisteria/12 text-wisteria)">
        <IconPhoto class="size-10" />
      </span>
      <h1 class="display mt-8 text-4xl">
        {greeting()}, {user()?.name.split(" ")[0]}
      </h1>
      <p class="mt-3 max-w-md text-[17px] leading-relaxed muted">
        Your library will appear here soon. Imora is still learning to show photos, albums and memories.
      </p>
    </section>
  );
}
