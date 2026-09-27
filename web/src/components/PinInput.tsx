import { createEffect, For, onSettled } from "solid-js";

const LENGTH = 6;

/** six digit boxes, typing moves forward and `onComplete` fires once all six are filled. */
export default function PinInput(props: {
  value: string;
  onChange: (value: string) => void;
  onComplete?: (value: string) => void;
  label: string;
  autofocus?: boolean;
  invalid?: boolean;
  disabled?: boolean;
}) {
  const boxes: HTMLInputElement[] = [];
  // signal writes land on the next flush, keystrokes in a row read this copy instead of the stale prop.
  let value = "";
  createEffect(
    () => props.value,
    (next) => {
      value = next;
    },
  );

  onSettled(() => {
    if (props.autofocus) requestAnimationFrame(() => boxes[0]?.focus());
  });

  const change = (next: string) => {
    value = next;
    props.onChange(next);
  };

  const set = (typed: string, focus: number) => {
    const next = typed.replace(/\D/g, "").slice(0, LENGTH);
    change(next);
    boxes[Math.min(focus, LENGTH - 1)]?.focus();
    if (next.length === LENGTH) props.onComplete?.(next);
  };

  const input = (index: number, digits: string) => {
    if (!digits) return;
    set(value.slice(0, index) + digits, index + digits.length);
  };

  const keydown = (index: number, event: KeyboardEvent) => {
    if (event.key === "Backspace") {
      event.preventDefault();
      const end = value.length > index ? index : index - 1;
      if (end < 0) return;
      change(value.slice(0, end));
      boxes[end]?.focus();
    } else if (event.key === "ArrowLeft") boxes[index - 1]?.focus();
    else if (event.key === "ArrowRight") boxes[index + 1]?.focus();
  };

  return (
    <div class="flex justify-center gap-2" role="group" aria-label={props.label}>
      <For each={Array.from({ length: LENGTH }, (_, index) => index)}>
        {(index) => (
          <input
            ref={(element) => (boxes[index] = element)}
            class={[
              "size-12 rounded-xl border bg-well text-center text-xl font-semibold outline-none transition focus:(border-amethyst bg-card ring-4 ring-amethyst/15) dark:(bg-panel-raised focus:bg-panel)",
              props.invalid ? "border-danger dark:border-danger-dark" : "border-transparent",
            ]}
            type="password"
            inputmode="numeric"
            autocomplete="off"
            maxlength={LENGTH}
            aria-label={`${props.label}, digit ${index + 1}`}
            disabled={props.disabled}
            value={props.value[index] ?? ""}
            onFocus={(event) => {
              // boxes fill in order, focusing past the end jumps back to the first empty one.
              if (index > value.length) boxes[value.length]?.focus();
              else event.currentTarget.select();
            }}
            onInput={(event) => {
              const digits = event.currentTarget.value.replace(/\D/g, "");
              event.currentTarget.value = value[index] ?? "";
              // a keystroke keeps the digit just typed, autofill hands over the whole code.
              input(index, event.inputType === "insertText" ? digits.slice(-1) : digits);
            }}
            onPaste={(event) => {
              event.preventDefault();
              input(index, (event.clipboardData?.getData("text") ?? "").replace(/\D/g, ""));
            }}
            onKeyDown={(event) => keydown(index, event)}
          />
        )}
      </For>
    </div>
  );
}
