import type { User } from "../api";

export default function Avatar(props: { user: User; size?: number }) {
  return (
    <span
      class="avatar"
      data-color={props.user.avatarColor}
      style={{ "--size": `${props.size ?? 32}px` }}
      aria-hidden="true"
    >
      {props.user.name.trim().charAt(0).toUpperCase() || "?"}
    </span>
  );
}
