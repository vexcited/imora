import { Show } from "solid-js";

/** a labelled switch, a checkbox styled as a toggle. */
export default function Toggle(props: {
  label: string;
  hint?: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label class={["flex items-center gap-3 py-2.5", props.disabled ? "opacity-50" : "cursor-pointer"]}>
      <span class="min-w-0 flex-1">
        <span class="block text-[15px] font-medium">{props.label}</span>
        <Show when={props.hint}>
          <span class="block text-[13px] muted">{props.hint}</span>
        </Show>
      </span>
      <input
        type="checkbox"
        class="peer sr-only"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(event) => props.onChange(event.currentTarget.checked)}
      />
      <span
        class={[
          "relative h-7 w-12 shrink-0 rounded-full transition peer-focus-visible:(ring-2 ring-amethyst ring-offset-2)",
          props.checked ? "bg-grape dark:bg-wisteria" : "bg-well dark:bg-panel-raised",
        ]}
      >
        <span
          class={[
            "absolute top-0.5 size-6 rounded-full bg-white shadow transition-all",
            props.checked ? "left-5.5" : "left-0.5",
          ]}
        />
      </span>
    </label>
  );
}
