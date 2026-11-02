import { createEffect, createSignal, For, Show, untrack } from "solid-js";
import IconCheck from "~icons/tabler/check";

import type { UserSummary } from "../albums/api";
import type { User } from "../api";
import Alert from "../components/Alert";
import Avatar from "../components/Avatar";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import type { Person, PersonRole } from "./api";
import { PersonAvatar } from "./PersonPicker";
import { groupMembers, personUsers, ROLES } from "./sharing";

/** a user to tick in a list, like the album invites. */
export function PickableUser(props: { user: UserSummary; picked: boolean; onToggle: () => void }) {
  return (
    <button
      class="flex w-full items-center gap-3 rounded-2xl px-1 py-2 text-left transition hover:bg-well dark:hover:bg-panel-raised"
      aria-pressed={props.picked ? "true" : "false"}
      onClick={() => props.onToggle()}
    >
      <Avatar user={props.user} size={36} />
      <span class="min-w-0 flex-1">
        <span class="block truncate text-[15px] font-medium">{props.user.name}</span>
        <span class="block truncate text-[13px] muted">{props.user.email}</span>
      </span>
      <span
        class={[
          "grid size-6 place-items-center rounded-full border transition",
          props.picked
            ? "border-grape bg-grape text-white dark:(border-wisteria bg-wisteria text-ink)"
            : "border-hairline dark:border-hairline-dark",
        ]}
      >
        <Show when={props.picked}>
          <IconCheck class="size-4" />
        </Show>
      </span>
    </button>
  );
}

export function RoleField(props: { value: PersonRole; onChange: (role: PersonRole) => void }) {
  return (
    <label class="flex flex-col gap-1.5">
      <span class="text-[13px] font-medium">Access</span>
      <select
        class="field"
        value={props.value}
        onChange={(event) => props.onChange(event.currentTarget.value as PersonRole)}
      >
        <For each={ROLES}>{(role) => <option value={role.value}>{role.label}</option>}</For>
      </select>
      <span class="text-[12px] muted">{ROLES.find((role) => role.value === props.value)?.hint}</span>
    </label>
  );
}

/** says that people can only be shared inside the cluster group, with a way there. */
export function NoMembers() {
  return (
    <p class="text-[14px] muted">
      People can only be shared with the members of your cluster group.{" "}
      <a class="font-medium text-grape hover:underline dark:text-wisteria" href="/user-settings/sharing">
        Invite someone
      </a>
    </p>
  );
}

/** upstream's `PersonBulkShareModal`: shares `people`, or every person of the user, with members of the group. */
export default function SharePeopleDialog(props: {
  open: boolean;
  me: User;
  /** all of the user's people when missing. */
  people?: Person[];
  /** users ticked when the dialog opens. */
  preset?: string[];
  onClose: () => void;
  onShared?: () => void;
}) {
  const [members, setMembers] = createSignal<UserSummary[]>();
  const [picked, setPicked] = createSignal(new Set<string>());
  const [role, setRole] = createSignal<PersonRole>("write");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setPicked(new Set(untrack(() => props.preset) ?? []));
      setError(void 0);
      setMembers(void 0);
      groupMembers(untrack(() => props.me))
        .then(setMembers)
        .catch(() => setMembers([]));
    },
  );

  const toggle = (id: string) =>
    setPicked((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const share = async () => {
    setBusy(true);
    setError(void 0);
    try {
      const target = props.people ? { personIds: props.people.map((person) => person.id) } : "everyone";
      await personUsers.share(target, [...picked()], role());
      toast("Access saved");
      props.onShared?.();
      props.onClose();
    } catch (error) {
      setError((error as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const count = () => props.people?.length ?? 0;

  return (
    <Dialog
      open={props.open}
      title={props.people ? "Share people" : "Share all your people"}
      onClose={() => !busy() && props.onClose()}
      footer={
        <>
          <button class="btn-quiet" disabled={busy()} onClick={() => props.onClose()}>
            Cancel
          </button>
          <button class="btn-primary py-2" disabled={busy() || picked().size === 0} onClick={share}>
            Share{picked().size ? ` with ${picked().size}` : ""}
          </button>
        </>
      }
    >
      <div class="flex flex-col gap-5 pb-2">
        <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
        <p class="text-[14px] muted">
          {props.people
            ? `They can see or manage ${count() === 1 ? "this person" : `these ${count()} people`} with you.`
            : "They can see or manage all of your people with you."}{" "}
          Sharing people does not share any photos.
        </p>
        <Show when={props.people?.length}>
          <div class="flex items-center -space-x-2">
            <For each={props.people!.slice(0, 8)} keyed={(person) => person.id}>
              {(person) => (
                <span class="rounded-full ring-2 ring-card dark:ring-panel">
                  <PersonAvatar person={person()} size={36} />
                </span>
              )}
            </For>
            <Show when={count() > 8}>
              <span class="pl-4 text-[13px] muted">and {count() - 8} more</span>
            </Show>
          </div>
        </Show>
        <Show
          when={members()}
          fallback={
            <div class="grid h-24 place-items-center">
              <Spinner />
            </div>
          }
        >
          {(list) => (
            <Show when={list().length} fallback={<NoMembers />}>
              <section>
                <h3 class="section-label px-0">Share with</h3>
                <For each={list()} keyed={(user) => user.id}>
                  {(user) => (
                    <PickableUser user={user()} picked={picked().has(user().id)} onToggle={() => toggle(user().id)} />
                  )}
                </For>
              </section>
              <RoleField value={role()} onChange={setRole} />
            </Show>
          )}
        </Show>
      </div>
    </Dialog>
  );
}
