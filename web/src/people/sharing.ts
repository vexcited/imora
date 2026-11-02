import type { UserSummary } from "../albums/api";
import { api, type User } from "../api";
import type { PersonRole } from "./api";

export type ClusterGroupRequest = { id: string; clusterGroupId: string; userId: string; createdAt: string };

/** one person shared by `sharedBy` with `sharedWith`. */
export type PersonUser = {
  personId: string;
  sharedById: string;
  sharedWithId: string;
  role: PersonRole;
  sharedBy: UserSummary;
  sharedWith: UserSummary;
};

export const ROLES: { value: PersonRole; label: string; hint: string }[] = [
  { value: "read", label: "Can view", hint: "Sees the person, their name and birthday." },
  { value: "write", label: "Can edit", hint: "Can also rename them and set their birthday, for you too." },
  { value: "admin", label: "Can manage", hint: "Can also merge and delete them." },
];

export const roleLabel = (role: PersonRole) => ROLES.find((item) => item.value === role)?.label ?? role;

export const clusterGroups = {
  /** the invites the signed in user received. */
  received: () => api<ClusterGroupRequest[]>("GET", "/cluster-groups/requests"),
  /** joins the group, the user's people get copies for the group's shared people. */
  accept: (requestId: string) => api<void>("POST", `/cluster-groups/requests/${requestId}/accept`),
  /** declines a received invite, or cancels one the user's group sent. */
  removeRequest: (requestId: string) => api<void>("DELETE", `/cluster-groups/requests/${requestId}`),
  sent: (id: string) => api<ClusterGroupRequest[]>("GET", `/cluster-groups/${id}/requests`),
  /** the members, the signed in user first. */
  users: (id: string) => api<UserSummary[]>("GET", `/cluster-groups/${id}/users`),
  invite: (id: string, userId: string) => api<ClusterGroupRequest>("PUT", `/cluster-groups/${id}/requests`, { userId }),
  regeneratePeople: (id: string) => api<void>("POST", `/cluster-groups/${id}/regenerate-people`),
  /** fails while nobody else is in the group. */
  leave: (id: string) => api<void>("POST", `/cluster-groups/${id}/leave`),
};

/** the other members of `me`'s cluster group, the only users people can be shared with. */
export const groupMembers = async (me: User) =>
  me.clusterGroupId ? (await clusterGroups.users(me.clusterGroupId)).filter((user) => user.id !== me.id) : [];

export const personUsers = {
  list: (
    filter: {
      personId?: string;
      direction?: "shared-by" | "shared-with";
      sharedById?: string;
      sharedWithId?: string;
      role?: PersonRole;
    } = {},
  ) => {
    const search = new URLSearchParams();
    for (const [key, value] of Object.entries(filter)) if (value !== void 0) search.set(key, value);
    return api<PersonUser[]>("GET", `/people/users${search.size ? `?${search}` : ""}`);
  },
  /** shares `personIds`, or every person of the user with `everyone`, with members of their cluster group. */
  share: (target: { personIds: string[] } | "everyone", sharedWithIds: string[], role: PersonRole) =>
    api<void>(
      "PUT",
      "/people/users",
      target === "everyone"
        ? { type: "everyone", sharedWithIds, role }
        : { personIds: target.personIds, sharedWithIds, role },
    ),
  remove: (shares: { personId: string; sharedWithId: string; sharedById?: string }[]) =>
    api<void>("DELETE", "/people/users", shares),
};
