import { Portal } from "@solidjs/web";
import { createSignal, Show } from "solid-js";

type Action = { label: string; run: () => void };

const [message, setMessage] = createSignal<{ text: string; action?: Action }>();
let timer: ReturnType<typeof setTimeout> | undefined;

/** shows `text` at the bottom of the screen for a few seconds, with an optional button like undo. */
export function toast(text: string, duration = 3500, action?: Action) {
  clearTimeout(timer);
  setMessage({ text, action });
  timer = setTimeout(() => setMessage(undefined), duration);
}

/** where toasts render, mounted once by the app. */
export default function Toaster() {
  return (
    <Show when={message()}>
      {(current) => (
        <Portal>
          <div
            role="status"
            class="fixed bottom-6 left-1/2 z-50 flex max-w-[calc(100%-2rem)] -translate-x-1/2 items-center gap-3 rounded-full bg-ink px-5 py-2.5 text-center text-sm font-medium text-white shadow-xl dark:(bg-snow text-ink)"
          >
            {current().text}
            <Show when={current().action}>
              {(action) => (
                <button
                  class="-my-1 -mr-2 rounded-full px-3 py-1 font-semibold text-lavender hover:bg-white/10 dark:(text-grape hover:bg-black/8)"
                  onClick={() => {
                    setMessage(undefined);
                    action().run();
                  }}
                >
                  {action().label}
                </button>
              )}
            </Show>
          </div>
        </Portal>
      )}
    </Show>
  );
}
