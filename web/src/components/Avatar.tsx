import { createSignal, Show } from "solid-js";

export type AvatarUser = {
  id: string;
  name: string;
  profileImagePath: string;
  avatarColor: string;
  profileChangedAt: string;
};

// the immich avatar palette, `primary` follows the imora tint.
export const AVATAR_BACKGROUNDS: Record<string, string> = {
  primary: "bg-amethyst",
  pink: "bg-pink-400",
  red: "bg-red-400",
  yellow: "bg-yellow-500",
  blue: "bg-sky-500",
  green: "bg-emerald-500",
  purple: "bg-violet-500",
  orange: "bg-orange-400",
  gray: "bg-zinc-400",
  amber: "bg-amber-500",
};

export default function Avatar(props: { user: AvatarUser; size?: number }) {
  const [broken, setBroken] = createSignal(false);
  const size = () => props.size ?? 32;
  const src = () =>
    `/api/users/${props.user.id}/profile-image?updatedAt=${encodeURIComponent(props.user.profileChangedAt)}`;

  return (
    <span
      class={[
        "inline-grid shrink-0 place-items-center overflow-hidden rounded-full font-semibold text-white select-none ring-1 ring-black/5 dark:ring-white/10",
        AVATAR_BACKGROUNDS[props.user.avatarColor] ?? AVATAR_BACKGROUNDS.primary,
      ]}
      style={{ width: `${size()}px`, height: `${size()}px`, "font-size": `${size() * 0.4}px` }}
    >
      <Show
        when={props.user.profileImagePath && !broken()}
        fallback={<span aria-hidden="true">{props.user.name.trim().charAt(0).toUpperCase() || "?"}</span>}
      >
        <img class="size-full object-cover" src={src()} alt={props.user.name} onError={() => setBroken(true)} />
      </Show>
    </span>
  );
}
