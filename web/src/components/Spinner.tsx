import IconLoader from "~icons/tabler/loader-2";

export default function Spinner(props: { fullscreen?: boolean }) {
  return (
    <div class={["grid place-items-center faint", props.fullscreen ? "min-h-screen" : "py-16"]} role="status">
      <IconLoader class="size-6 animate-spin" aria-label="Loading" />
    </div>
  );
}
