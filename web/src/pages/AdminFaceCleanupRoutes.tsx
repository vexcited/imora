// the face cleanup pages share one route, the router's types stay shallow. gallery's `/scan` is the
// overview here, which holds the scan.

import { useParams } from "@solidjs/router";
import { Match, Switch } from "solid-js";

import AdminFaceCleanup from "./AdminFaceCleanup";
import AdminFacePeople from "./AdminFacePeople";
import AdminFaceResolutions from "./AdminFaceResolutions";
import AdminFaceReview from "./AdminFaceReview";

export default function AdminFaceCleanupRoutes() {
  const params = useParams<{ personId?: string }>();
  const nested = () => window.location.pathname.startsWith("/admin/face-cleanup/people/");
  return (
    <Switch fallback={<AdminFaceReview />}>
      <Match when={!params.personId || params.personId === "scan"}>
        <AdminFaceCleanup />
      </Match>
      <Match when={params.personId === "people" && !nested()}>
        <AdminFacePeople />
      </Match>
      <Match when={params.personId === "resolutions"}>
        <AdminFaceResolutions />
      </Match>
    </Switch>
  );
}
