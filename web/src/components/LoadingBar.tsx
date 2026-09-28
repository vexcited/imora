import { useIsRouting } from "@solidjs/router";
import { createEffect, createSignal, Show } from "solid-js";

/** gallery's navigation bar: after 100ms of a route change, so fast loads do not flicker. */
export default function LoadingBar() {
  const routing = useIsRouting();
  const [shown, setShown] = createSignal(false);

  createEffect(routing, (active) => {
    if (!active) return void setShown(false);
    const timer = setTimeout(() => setShown(true), 100);
    return () => clearTimeout(timer);
  });

  return (
    <Show when={shown()}>
      <div
        class="pointer-events-none fixed inset-x-0 top-0 z-[100] h-[3px] bg-white dark:bg-night"
        role="progressbar"
        aria-label="Loading"
      >
        <span class="navigation-progress block h-full bg-amethyst" />
      </div>
    </Show>
  );
}
