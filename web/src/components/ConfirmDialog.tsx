import type { JSX } from "@solidjs/web";
import { createSignal } from "solid-js";

import Dialog from "./Dialog";

/** asks before an action, the confirm button waits for `onConfirm` to settle. */
export default function ConfirmDialog(props: {
  open: boolean;
  title: string;
  children: JSX.Element;
  confirm: string;
  danger?: boolean;
  onConfirm: () => Promise<void> | void;
  onClose: () => void;
}) {
  const [busy, setBusy] = createSignal(false);

  const run = async () => {
    setBusy(true);
    try {
      await props.onConfirm();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={props.open}
      title={props.title}
      onClose={() => !busy() && props.onClose()}
      footer={
        <>
          <button class="btn-quiet" disabled={busy()} onClick={() => props.onClose()}>
            Cancel
          </button>
          <button
            class={
              props.danger
                ? "btn-danger bg-danger px-5 py-2.5 text-white hover:bg-danger/90 dark:(bg-danger-dark text-ink)"
                : "btn-primary py-2.5"
            }
            disabled={busy()}
            onClick={run}
          >
            {props.confirm}
          </button>
        </>
      }
    >
      <div class="text-[15px] leading-relaxed muted">{props.children}</div>
    </Dialog>
  );
}
