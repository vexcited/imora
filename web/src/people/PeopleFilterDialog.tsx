import { createEffect, createSignal, For, untrack } from "solid-js";

import type { UserSummary } from "../albums/api";
import type { User } from "../api";
import Dialog from "../components/Dialog";
import Toggle from "../components/Toggle";
import type { PeopleFilter } from "./api";

export const hasFilter = (filter: PeopleFilter) => Object.values(filter).some((value) => value !== void 0);

function UserSelect(props: {
  label: string;
  value: string;
  me: User;
  members: UserSummary[];
  onChange: (id: string) => void;
}) {
  return (
    <label class="flex flex-col gap-1.5">
      <span class="text-[13px] font-medium">{props.label}</span>
      <select class="field" value={props.value} onChange={(event) => props.onChange(event.currentTarget.value)}>
        <option value="">Anyone</option>
        <option value={props.me.id}>You</option>
        <For each={props.members}>{(user) => <option value={user.id}>{user.name}</option>}</For>
      </select>
    </label>
  );
}

/** upstream's `PeopleFilterModal`: people shared by or with someone, and favorites. */
export default function PeopleFilterDialog(props: {
  open: boolean;
  filter: PeopleFilter;
  me: User;
  /** the other members of the cluster group. */
  members: UserSummary[];
  onClose: () => void;
  onApply: (filter: PeopleFilter) => void;
}) {
  const [sharedById, setSharedById] = createSignal("");
  const [sharedWithId, setSharedWithId] = createSignal("");
  const [favorites, setFavorites] = createSignal(false);

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      const filter = untrack(() => props.filter);
      setSharedById(filter.sharedById ?? "");
      setSharedWithId(filter.sharedWithId ?? "");
      setFavorites(!!filter.isFavorite);
    },
  );

  return (
    <Dialog
      open={props.open}
      title="Filter people"
      onClose={props.onClose}
      footer={
        <>
          <button class="btn-quiet" onClick={() => props.onApply({})}>
            Reset
          </button>
          <button
            class="btn-primary py-2"
            onClick={() =>
              props.onApply({
                sharedById: sharedById() || void 0,
                sharedWithId: sharedWithId() || void 0,
                isFavorite: favorites() || void 0,
              })
            }
          >
            Apply
          </button>
        </>
      }
    >
      <div class="flex flex-col gap-4 pb-2">
        <UserSelect
          label="Shared by"
          value={sharedById()}
          me={props.me}
          members={props.members}
          onChange={setSharedById}
        />
        <UserSelect
          label="Shared with"
          value={sharedWithId()}
          me={props.me}
          members={props.members}
          onChange={setSharedWithId}
        />
        <Toggle label="Favorites only" checked={favorites()} onChange={setFavorites} />
      </div>
    </Dialog>
  );
}
