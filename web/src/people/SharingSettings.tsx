import { revalidate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconRefresh from "~icons/tabler/refresh";
import IconShare from "~icons/tabler/share";
import IconUserPlus from "~icons/tabler/user-plus";

import { listUsers, type UserSummary } from "../albums/api";
import { ApiError, currentUser, type User } from "../api";
import Avatar from "../components/Avatar";
import ConfirmDialog from "../components/ConfirmDialog";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { getMe } from "../queries";
import { displayName, people, type Person, type PersonRole } from "./api";
import { PersonAvatar } from "./PersonPicker";
import SharePeopleDialog, { PickableUser } from "./SharePeopleDialog";
import { clusterGroups, personUsers, ROLES, type ClusterGroupRequest, type PersonUser } from "./sharing";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

async function attempt(task: () => Promise<unknown>, done?: string) {
  try {
    await task();
    if (done) toast(done);
    return true;
  } catch (error) {
    toast(message(error));
    return false;
  }
}

function UserLine(props: { user: UserSummary; you?: boolean }) {
  return (
    <>
      <Avatar user={props.user} size={40} />
      <div class="min-w-0 flex-1">
        <p class="truncate font-medium">
          {props.user.name}
          {props.you ? " (you)" : ""}
        </p>
        <p class="truncate text-[13px] muted">{props.user.email}</p>
      </div>
    </>
  );
}

/** upstream's `ClusterGroupUserSelectionModal`: users to invite to the group. */
function InviteDialog(props: {
  open: boolean;
  users: UserSummary[];
  onClose: () => void;
  onInvite: (ids: string[]) => Promise<void>;
}) {
  const [picked, setPicked] = createSignal(new Set<string>());
  const [busy, setBusy] = createSignal(false);
  const toggle = (id: string) =>
    setPicked((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const invite = async () => {
    setBusy(true);
    await props.onInvite([...picked()]);
    setBusy(false);
    setPicked(new Set<string>());
  };
  return (
    <Dialog
      open={props.open}
      title="Invite to the group"
      onClose={() => !busy() && props.onClose()}
      footer={
        <button class="btn-primary py-2" disabled={busy() || picked().size === 0} onClick={invite}>
          Invite{picked().size ? ` ${picked().size}` : ""}
        </button>
      }
    >
      <Show when={props.users.length} fallback={<p class="py-6 text-center text-sm muted">Nobody left to invite.</p>}>
        <div class="pb-2">
          <For each={props.users} keyed={(user) => user.id}>
            {(user) => (
              <PickableUser user={user()} picked={picked().has(user().id)} onToggle={() => toggle(user().id)} />
            )}
          </For>
        </div>
      </Show>
    </Dialog>
  );
}

/** upstream's `ClusterGroupUsersModal`: the group behind a received invite. */
function InviteReview(props: {
  request?: ClusterGroupRequest;
  onClose: () => void;
  onAnswer: (accept: boolean) => void;
}) {
  const [members, setMembers] = createSignal<UserSummary[]>();
  createEffect(
    () => props.request?.clusterGroupId,
    (id) => {
      if (!id) return;
      setMembers(void 0);
      clusterGroups
        .users(id)
        .then(setMembers)
        .catch(() => setMembers([]));
    },
  );
  return (
    <Dialog
      open={!!props.request}
      title="Join this group?"
      onClose={props.onClose}
      footer={
        <>
          <button class="btn-danger" onClick={() => props.onAnswer(false)}>
            Decline
          </button>
          <button class="btn-primary py-2" onClick={() => props.onAnswer(true)}>
            Join
          </button>
        </>
      }
    >
      <div class="flex flex-col gap-3 pb-2">
        <p class="text-[14px] muted">
          Faces in your photos are then recognised together with the photos of everyone in the group, and you leave your
          current group.
        </p>
        <Show
          when={members()}
          fallback={
            <div class="grid h-20 place-items-center">
              <Spinner />
            </div>
          }
        >
          <For each={members()!} keyed={(user) => user.id}>
            {(user) => (
              <div class="flex items-center gap-3 py-1.5">
                <UserLine user={user()} />
              </div>
            )}
          </For>
        </Show>
      </div>
    </Dialog>
  );
}

const BLANK = (id: string): Person => ({
  id,
  name: "",
  birthDate: null,
  thumbnailPath: "",
  isHidden: false,
  type: "person",
  species: null,
});

/** the people one user shares with another, grouped like upstream's partner cards. */
type Shares = { user: UserSummary; byMe: PersonUser[]; withMe: PersonUser[] };

/** the cluster group, its invites, and the people shared inside it. */
export default function SharingSettings() {
  const [me, setMe] = createSignal<User>();
  const [members, setMembers] = createSignal<UserSummary[]>();
  const [sent, setSent] = createSignal<ClusterGroupRequest[]>([]);
  const [received, setReceived] = createSignal<ClusterGroupRequest[]>([]);
  const [users, setUsers] = createSignal<UserSummary[]>([]);
  const [shares, setShares] = createSignal<PersonUser[]>([]);
  const [own, setOwn] = createSignal(new Map<string, Person>());
  const [inviting, setInviting] = createSignal(false);
  const [reviewing, setReviewing] = createSignal<ClusterGroupRequest>();
  const [leaving, setLeaving] = createSignal(false);
  const [regenerating, setRegenerating] = createSignal(false);
  const [sharingAll, setSharingAll] = createSignal<string>();

  const refreshGroup = async () => {
    const user = await currentUser();
    if (!user) return;
    setMe(user);
    const id = user.clusterGroupId;
    const [groupUsers, groupSent, groupReceived, everyone] = await Promise.all([
      id ? clusterGroups.users(id) : Promise.resolve([user]),
      id ? clusterGroups.sent(id) : Promise.resolve([]),
      clusterGroups.received(),
      listUsers(),
    ]);
    setMembers(groupUsers);
    setSent(groupSent);
    setReceived(groupReceived);
    setUsers(everyone);
  };

  const refreshShares = async () => {
    const [list, page] = await Promise.all([personUsers.list(), people.own({ withHidden: true, size: 1000 })]);
    setShares(list);
    setOwn(new Map(page.people.map((person) => [person.id, person])));
  };

  const refresh = () => attempt(() => Promise.all([refreshGroup(), refreshShares()]));
  onSettled(() => {
    void refresh();
  });

  const userById = createMemo(() => new Map([...users(), ...(members() ?? [])].map((user) => [user.id, user])));
  const candidates = createMemo(() => {
    const excluded = new Set([...(members() ?? []).map((user) => user.id), ...sent().map((request) => request.userId)]);
    return users().filter((user) => !excluded.has(user.id) && user.id !== me()?.id);
  });
  const others = createMemo(() => (members() ?? []).filter((user) => user.id !== me()?.id));

  const grouped = createMemo(() => {
    const myId = me()?.id;
    const byUser = new Map<string, Shares>();
    for (const share of shares()) {
      const mine = share.sharedById === myId;
      const user = mine ? share.sharedWith : share.sharedBy;
      const entry = byUser.get(user.id) ?? { user, byMe: [], withMe: [] };
      (mine ? entry.byMe : entry.withMe).push(share);
      byUser.set(user.id, entry);
    }
    return [...byUser.values()].sort((a, b) => a.user.name.localeCompare(b.user.name));
  });

  const invite = async (ids: string[]) => {
    const id = me()?.clusterGroupId;
    if (!id) return;
    const done = await attempt(
      async () => {
        for (const userId of ids) await clusterGroups.invite(id, userId);
      },
      `Invited ${ids.length} ${ids.length === 1 ? "person" : "people"}`,
    );
    if (done) setInviting(false);
    await attempt(refreshGroup);
  };

  const answer = async (request: ClusterGroupRequest, accept: boolean) => {
    setReviewing(void 0);
    await attempt(
      () => (accept ? clusterGroups.accept(request.id) : clusterGroups.removeRequest(request.id)),
      accept ? "Joined the group" : "Invite declined",
    );
    if (accept) revalidate(getMe.key);
    await refresh();
  };

  const cancel = async (request: ClusterGroupRequest) => {
    await attempt(() => clusterGroups.removeRequest(request.id), "Invite cancelled");
    await attempt(refreshGroup);
  };

  const leave = async () => {
    const id = me()?.clusterGroupId;
    if (id) await attempt(() => clusterGroups.leave(id), "Left the group");
    setLeaving(false);
    revalidate(getMe.key);
    await refresh();
  };

  const regenerate = async () => {
    const id = me()?.clusterGroupId;
    if (id) await attempt(() => clusterGroups.regeneratePeople(id), "Facial recognition started again");
    setRegenerating(false);
  };

  const changeRole = async (share: PersonUser, value: string) => {
    await attempt(
      () =>
        value === "remove"
          ? personUsers.remove([{ personId: share.personId, sharedWithId: share.sharedWithId }])
          : personUsers.share({ personIds: [share.personId] }, [share.sharedWithId], value as PersonRole),
      value === "remove" ? "Stopped sharing" : "Access saved",
    );
    await attempt(refreshShares);
  };

  return (
    <Show when={me() && members()} fallback={<Spinner />}>
      <section>
        <div class="flex items-end justify-between px-1 pb-2">
          <h2 class="text-[13px] font-medium muted">People cluster group</h2>
          <button class="btn-quiet" onClick={() => setInviting(true)}>
            <IconUserPlus class="size-4.5" />
            Invite
          </button>
        </div>
        <ul class="list-card">
          <li class="list-row">
            <p class="text-[14px] muted">
              Faces are recognised across the photos of everyone in the group, so the same person gets one card for all
              of you.
            </p>
          </li>
          <For each={members()!} keyed={(user) => user.id}>
            {(user) => (
              <li class="list-row">
                <UserLine user={user()} you={user().id === me()!.id} />
                <Show when={user().id === me()!.id && others().length > 0}>
                  <button class="btn-danger" onClick={() => setLeaving(true)}>
                    Leave
                  </button>
                </Show>
              </li>
            )}
          </For>
        </ul>
        <Show when={others().length > 0}>
          <button class="btn-quiet ml-2 mt-3" onClick={() => setRegenerating(true)}>
            <IconRefresh class="size-4.5" />
            Recognise faces again
          </button>
        </Show>
      </section>

      <Show when={received().length || sent().length}>
        <section>
          <h2 class="section-label">Pending invites</h2>
          <ul class="list-card">
            <For each={received()} keyed={(request) => request.id}>
              {(request) => (
                <li class="list-row">
                  <div class="min-w-0 flex-1">
                    <p class="font-medium">You are invited to another group</p>
                    <p class="text-[13px] muted">Joining it leaves your current group.</p>
                  </div>
                  <button class="btn-quiet" onClick={() => setReviewing(request())}>
                    View group
                  </button>
                </li>
              )}
            </For>
            <For each={sent()} keyed={(request) => request.id}>
              {(request) => (
                <li class="list-row">
                  <Show
                    when={userById().get(request().userId)}
                    fallback={<p class="min-w-0 flex-1 truncate font-medium">{request().userId}</p>}
                  >
                    {(user) => <UserLine user={user()} />}
                  </Show>
                  <span class="chip">Invited</span>
                  <button class="btn-danger" onClick={() => cancel(request())}>
                    Cancel
                  </button>
                </li>
              )}
            </For>
          </ul>
        </section>
      </Show>

      <section>
        <div class="flex items-end justify-between px-1 pb-2">
          <h2 class="text-[13px] font-medium muted">Shared people</h2>
        </div>
        <Show
          when={others().length || grouped().length}
          fallback={
            <div class="surface p-6 text-[14px] muted">
              Invite someone to your group to share people with them. Sharing a person does not share any photos.
            </div>
          }
        >
          <div class="flex flex-col gap-4">
            <For
              each={[
                ...grouped(),
                ...others()
                  .filter((user) => !grouped().some((entry) => entry.user.id === user.id))
                  .map((user) => ({ user, byMe: [], withMe: [] }) as Shares),
              ]}
              keyed={(entry) => entry.user.id}
            >
              {(entry) => (
                <ul class="list-card">
                  <li class="list-row">
                    <UserLine user={entry().user} />
                    <Show when={others().some((user) => user.id === entry().user.id)}>
                      <button class="btn-quiet" onClick={() => setSharingAll(entry().user.id)}>
                        <IconShare class="size-4.5" />
                        Share all
                      </button>
                    </Show>
                  </li>
                  <Show
                    when={entry().byMe.length}
                    fallback={<li class="list-row text-[14px] muted">You share nobody with {entry().user.name}.</li>}
                  >
                    <For each={entry().byMe} keyed={(share) => share.personId}>
                      {(share) => {
                        const person = () => own().get(share().personId) ?? BLANK(share().personId);
                        return (
                          <li class="list-row py-2.5">
                            <PersonAvatar person={person()} size={36} />
                            <a
                              class={["min-w-0 flex-1 truncate font-medium hover:underline", { muted: !person().name }]}
                              href={`/people/${share().personId}`}
                            >
                              {displayName(person())}
                            </a>
                            <select
                              class="rounded-full bg-well px-2.5 py-1 text-[13px] outline-none dark:bg-panel-raised"
                              aria-label={`Access of ${entry().user.name} to ${displayName(person())}`}
                              value={share().role}
                              onChange={(event) => changeRole(share(), event.currentTarget.value)}
                            >
                              <For each={ROLES}>{(item) => <option value={item.value}>{item.label}</option>}</For>
                              <option value="remove">Stop sharing</option>
                            </select>
                          </li>
                        );
                      }}
                    </For>
                  </Show>
                  <Show when={entry().withMe.length}>
                    <li class="list-row">
                      <p class="min-w-0 flex-1 text-[14px]">
                        {entry().user.name} shares {entry().withMe.length}{" "}
                        {entry().withMe.length === 1 ? "person" : "people"} with you.
                      </p>
                      <a class="btn-quiet" href={`/people?sharedById=${entry().user.id}`}>
                        See them
                      </a>
                    </li>
                  </Show>
                </ul>
              )}
            </For>
          </div>
        </Show>
      </section>

      <InviteDialog open={inviting()} users={candidates()} onClose={() => setInviting(false)} onInvite={invite} />
      <InviteReview
        request={reviewing()}
        onClose={() => setReviewing(void 0)}
        onAnswer={(accept) => {
          const request = reviewing();
          if (request) void answer(request, accept);
        }}
      />
      <ConfirmDialog
        open={leaving()}
        title="Leave the group?"
        confirm="Leave"
        danger
        onConfirm={leave}
        onClose={() => setLeaving(false)}
      >
        Faces will no longer be recognised across the photos of everyone in the group.
      </ConfirmDialog>
      <ConfirmDialog
        open={regenerating()}
        title="Recognise faces again?"
        confirm="Start over"
        danger
        onConfirm={regenerate}
        onClose={() => setRegenerating(false)}
      >
        Every face in the photos of everyone in the group is grouped into people again, from scratch. The people of all
        members are deleted first, so the names and birthdays set so far are lost.
      </ConfirmDialog>
      <SharePeopleDialog
        open={!!sharingAll()}
        me={me()!}
        preset={sharingAll() ? [sharingAll()!] : []}
        onClose={() => setSharingAll(void 0)}
        onShared={() => void attempt(refreshShares)}
      />
    </Show>
  );
}
