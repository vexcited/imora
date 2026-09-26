export default function Logo(props: { size?: number; class?: string }) {
  return <img class={props.class} src="/logo.svg" width={props.size ?? 28} height={props.size ?? 28} alt="" />;
}
