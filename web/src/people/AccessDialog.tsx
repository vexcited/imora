import { createEffect, createMemo, createSignal, For, Show, untrack } from "solid-js";

import type { UserSummary } from "../albums/api";
import type { User } from "../api";
import Alert from "../components/Alert";
import Avatar from "../components/Avatar";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { displayName, type Person, type PersonRole } from "./api";
import { NoMembers, PickableUser } from "./SharePeopleDialog";
import { groupMembers, personUsers, ROLES, roleLabel } from "./sharing";

/** upstream's `PersonEditAccessModal`: who has access to one person, with their roles. */
export default function AccessDialog(props: {
  open: boolean;
  person: Person;
  me: User;
  onClose: () => void;
  /** reloads the person, whose `sharedWith` and `sharedBy` this dialog shows. */
  onChange: () => Promise<void> | void;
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
      setPicked(new Set<string>());
      setError(void 0);
      groupMembers(untrack(() => props.me))
        .then(setMembers)
        .catch(() => setMembers([]));
    },
  );

  const sharedWith = () => props.person.sharedWith ?? [];
  const sharedBy = () => props.person.sharedBy ?? [];
  const candidates = createMemo(() =>
    (members() ?? []).filter((user) => !sharedWith().some((shared) => shared.id === user.id)),
  );

  const run = async (task: () => Promise<unknown>) => {
    setBusy(true);
    setError(void 0);
    try {
      await task();
      await props.onChange();
    } catch (error) {
      setError((error as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const share = (userIds: string[], as: PersonRole) =>
    run(() => personUsers.share({ personIds: [props.person.id] }, userIds, as));

  const toggle = (id: string) =>
    setPicked((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const invite = async () => {
    await share([...picked()], role());
    setPicked(new Set<string>());
  };

  return (
    <Dialog
      open={props.open}
      title="Manage access"
      onClose={() => !busy() && props.onClose()}
      footer={
        picked().size > 0 ? (
          <>
            <select
              class="rounded-full bg-well px-3 py-2 text-[13px] font-medium outline-none dark:bg-panel-raised"
              aria-label="Access"
              value={role()}
              onChange={(event) => setRole(event.currentTarget.value as PersonRole)}
            >
              <For each={ROLES}>{(item) => <option value={item.value}>{item.label}</option>}</For>
            </select>
            <button class="btn-primary py-2" disabled={busy()} onClick={invite}>
              Share with {picked().size}
            </button>
          </>
        ) : (
          void 0
        )
      }
    >
      <div class="flex flex-col gap-5 pb-2">
        <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
        <p class="text-[14px] muted">
          Let people in your cluster group see or manage {displayName(props.person)} with you. Editors can rename them
          and set their birthday, managers can also merge and delete them. Sharing a person does not share any photos.
        </p>

        <section>
          <h3 class="section-label px-0">Shared by you</h3>
          <Show when={sharedWith().length} fallback={<p class="py-1 text-[14px] muted">Nobody else has access yet.</p>}>
            <For each={sharedWith()} keyed={(user) => user.id}>
              {(user) => (
                <div class="flex items-center gap-3 py-2">
                  <Avatar user={user()} size={36} />
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-[15px] font-medium">{user().name}</span>
                    <span class="block truncate text-[13px] muted">{user().email}</span>
                  </span>
                  <select
                    class="rounded-full bg-well px-2.5 py-1 text-[13px] outline-none dark:bg-panel-raised"
                    aria-label={`Access of ${user().name}`}
                    value={user().role}
                    disabled={busy()}
                    onChange={(event) => {
                      const value = event.currentTarget.value;
                      void (value === "remove"
                        ? run(() => personUsers.remove([{ personId: props.person.id, sharedWithId: user().id }]))
                        : share([user().id], value as PersonRole));
                    }}
                  >
                    <For each={ROLES}>{(item) => <option value={item.value}>{item.label}</option>}</For>
                    <option value="remove">Stop sharing</option>
                  </select>
                </div>
              )}
            </For>
          </Show>
        </section>

        <Show when={sharedBy().length}>
          <section>
            <h3 class="section-label px-0">Shared with you</h3>
            <For each={sharedBy()} keyed={(user) => user.id}>
              {(user) => (
                <div class="flex items-center gap-3 py-2">
                  <Avatar user={user()} size={36} />
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-[15px] font-medium">{user().name}</span>
                    <span class="block truncate text-[13px] muted">You {roleLabel(user().role).toLowerCase()}</span>
                  </span>
                  <Show
                    when={
                      !sharedWith().some((shared) => shared.id === user().id) &&
                      members()?.some((member) => member.id === user().id)
                    }
                  >
                    <button class="btn-quiet" disabled={busy()} onClick={() => share([user().id], role())}>
                      Share back
                    </button>
                  </Show>
                </div>
              )}
            </For>
          </section>
        </Show>

        <Show
          when={members()}
          fallback={
            <div class="grid h-16 place-items-center">
              <Spinner />
            </div>
          }
        >
          {(list) => (
            <Show when={list().length} fallback={<NoMembers />}>
              <Show when={candidates().length}>
                <section>
                  <h3 class="section-label px-0">Add people</h3>
                  <For each={candidates()} keyed={(user) => user.id}>
                    {(user) => (
                      <PickableUser user={user()} picked={picked().has(user().id)} onToggle={() => toggle(user().id)} />
                    )}
                  </For>
                </section>
              </Show>
            </Show>
          )}
        </Show>
      </div>
    </Dialog>
  );
}
