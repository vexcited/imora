import IconAlert from "~icons/tabler/alert-circle";

export default function Alert(props: { message: string }) {
  return (
    <p
      class="flex items-start gap-2.5 rounded-2xl bg-danger/8 px-4 py-3 text-sm text-danger dark:(bg-danger-dark/12 text-danger-dark)"
      role="alert"
    >
      <IconAlert class="mt-px size-4.5 shrink-0" />
      {props.message}
    </p>
  );
}
