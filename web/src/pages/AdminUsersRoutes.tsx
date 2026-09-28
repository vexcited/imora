// `/admin/users`, gallery's `/new`, a user's page and its `/edit` share one route, the router's types
// stay shallow.

import { useParams } from "@solidjs/router";
import { Show } from "solid-js";

import AdminUser from "./AdminUser";
import AdminUsers from "./AdminUsers";

export default function AdminUsersRoutes() {
  const params = useParams<{ id?: string }>();
  return (
    <Show when={params.id && params.id !== "new"} fallback={<AdminUsers />}>
      <AdminUser />
    </Show>
  );
}
