import { Portal, type JSX } from "@solidjs/web";
import { Show } from "solid-js";
import IconX from "~icons/tabler/x";

/** floats above the grid while assets are selected. */
export default function SelectionBar(props: { count: number; onClear: () => void; children: JSX.Element }) {
  return (
    <Show when={props.count > 0}>
      <Portal>
        <div class="pointer-events-none fixed inset-x-0 top-[4.25rem] z-20 flex justify-center px-4 lg:left-64">
          <div class="pointer-events-auto flex items-center gap-1 rounded-full border border-hairline bg-card/95 py-1.5 pl-2 pr-2 shadow-xl shadow-black/10 backdrop-blur-xl dark:(border-hairline-dark bg-panel-raised/95 shadow-black/50)">
            <button class="btn-quiet size-9 px-0" aria-label="Clear selection" onClick={() => props.onClear()}>
              <IconX class="size-5" />
            </button>
            <span class="px-2 text-sm font-semibold tabular-nums">{props.count} selected</span>
            <span class="mx-1 h-6 w-px bg-hairline dark:bg-hairline-dark" />
            {props.children}
          </div>
        </div>
      </Portal>
    </Show>
  );
}
