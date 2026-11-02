import type { JSX } from "@solidjs/web";
import { createEffect, createSignal, Show } from "solid-js";
import IconX from "~icons/tabler/x";

/** a modal on top of the page, built on the native `dialog` element. */
export default function Dialog(props: {
  open: boolean;
  title: string;
  onClose: () => void;
  children: JSX.Element;
  footer?: JSX.Element;
  wide?: boolean;
}) {
  let dialog!: HTMLDialogElement;
  // the content stays while the dialog plays its way out.
  const [shown, setShown] = createSignal(false);
  let leaving = false;

  createEffect(
    () => props.open,
    (open) => {
      if (open) {
        leaving = false;
        dialog.removeAttribute("data-closing");
        setShown(true);
        if (!dialog.open) dialog.showModal();
        return;
      }
      if (!dialog.open) return void setShown(false);
      leaving = true;
      dialog.setAttribute("data-closing", "");
      void Promise.allSettled(dialog.getAnimations().map((animation) => animation.finished)).then(() => {
        if (!leaving) return;
        dialog.removeAttribute("data-closing");
        dialog.close();
        setShown(false);
      });
    },
  );

  return (
    <dialog
      ref={dialog}
      class={[
        "motion-dialog surface m-auto w-[calc(100%-2rem)] max-h-[85vh] overflow-hidden p-0 text-ink shadow-2xl shadow-black/20 backdrop:(bg-black/40 backdrop-blur-sm) dark:(text-snow shadow-black/60)",
        props.wide ? "max-w-3xl" : "max-w-md",
      ]}
      onClose={() => props.open && props.onClose()}
      onCancel={(event) => {
        // escape closes through `open`, so the dialog can play its way out.
        event.preventDefault();
        props.onClose();
      }}
      onClick={(event) => event.target === dialog && props.onClose()}
    >
      <Show when={shown()}>
        <div class="flex max-h-[85vh] flex-col">
          <header class="flex items-center justify-between gap-4 px-6 pb-2 pt-5">
            <h2 class="display text-xl">{props.title}</h2>
            <button class="btn-quiet -mr-2 size-9 px-0" aria-label="Close" onClick={() => props.onClose()}>
              <IconX class="size-5" />
            </button>
          </header>
          <div class="min-h-0 flex-1 overflow-y-auto px-6 py-3">{props.children}</div>
          <Show when={props.footer}>
            <footer class="flex justify-end gap-2 border-t border-hairline px-6 py-4 dark:border-hairline-dark">
              {props.footer}
            </footer>
          </Show>
        </div>
      </Show>
    </dialog>
  );
}
