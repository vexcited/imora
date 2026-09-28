// `/admin/maintenance` and its integrity reports share one route, the router's types stay shallow.

import { useParams } from "@solidjs/router";
import { Show } from "solid-js";

import AdminIntegrityReport from "./AdminIntegrityReport";
import AdminMaintenance from "./AdminMaintenance";

export default function AdminMaintenanceRoutes() {
  const params = useParams<{ type?: string }>();
  return (
    <Show when={params.type} fallback={<AdminMaintenance />}>
      <AdminIntegrityReport />
    </Show>
  );
}
