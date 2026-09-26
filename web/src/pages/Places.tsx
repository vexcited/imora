import { Title } from "@solidjs/meta";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconMapPinOff from "~icons/tabler/map-pin-off";

import Spinner from "../components/Spinner";
import { search } from "../search/api";
import { searchUrl } from "../search/terms";
import type { Asset } from "../viewer/api";
import { CaptionedPhoto } from "./Explore";

export default function Places() {
  const [cities, setCities] = createSignal<Asset[]>();
  const [error, setError] = createSignal<string>();

  onSettled(() => {
    search.cities().then(setCities, (e) => setError((e as Error).message));
  });

  // one photo per city from the server, grouped here by country.
  const countries = createMemo(() => {
    const groups = new Map<string, Asset[]>();
    for (const asset of cities() ?? []) {
      const country = asset.exifInfo?.country || "Elsewhere";
      groups.set(country, [...(groups.get(country) ?? []), asset]);
    }
    return [...groups].sort(([a], [b]) => a.localeCompare(b));
  });

  return (
    <>
      <Title>Places · Imora</Title>
      <h1 class="display text-4xl">Places</h1>
      <p class="mt-2 text-[15px] muted">
        <Show when={cities()} fallback="Every city your photos were taken in.">
          {cities()!.length} cities across {countries().length} {countries().length === 1 ? "country" : "countries"}.
        </Show>
      </p>
      <Show when={error()}>
        {(message) => <p class="mt-6 text-sm text-danger dark:text-danger-dark">{message()}</p>}
      </Show>
      <Show
        when={cities()}
        fallback={
          <div class="grid h-40 place-items-center">
            <Spinner />
          </div>
        }
      >
        <Show
          when={cities()!.length}
          fallback={
            <div class="flex flex-col items-center gap-3 py-16 text-center muted">
              <IconMapPinOff class="size-10" />
              <p class="text-[15px]">No photos with a location yet.</p>
            </div>
          }
        >
          <div class="mt-10 flex flex-col gap-10">
            <For each={countries()} keyed={([country]) => country}>
              {(group) => (
                <section>
                  <h2 class="display mb-4 text-[22px]">{group()[0]}</h2>
                  <div class="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
                    <For each={group()[1]} keyed={(asset) => asset.id}>
                      {(asset) => (
                        <CaptionedPhoto
                          href={searchUrl({ city: asset().exifInfo?.city ?? undefined })}
                          asset={asset()}
                          caption={asset().exifInfo?.city ?? ""}
                        />
                      )}
                    </For>
                  </div>
                </section>
              )}
            </For>
          </div>
        </Show>
      </Show>
    </>
  );
}
