import { Portal } from "@solidjs/web";
import { createSignal, Show } from "solid-js";

const [message, setMessage] = createSignal<string>();
let timer: ReturnType<typeof setTimeout> | undefined;

/** shows `text` at the bottom of the screen for a few seconds. */
export function toast(text: string, duration = 3500) {
  clearTimeout(timer);
  setMessage(text);
  timer = setTimeout(() => setMessage(undefined), duration);
}

/** where toasts render, mounted once by the app. */
export default function Toaster() {
  return (
    <Show when={message()}>
      {(text) => (
        <Portal>
          <div
            role="status"
            class="fixed bottom-6 left-1/2 z-50 max-w-[calc(100%-2rem)] -translate-x-1/2 rounded-full bg-ink px-5 py-2.5 text-center text-sm font-medium text-white shadow-xl dark:(bg-snow text-ink)"
          >
            {text()}
          </div>
        </Portal>
      )}
    </Show>
  );
}
