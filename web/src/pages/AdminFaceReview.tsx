import { Title } from "@solidjs/meta";
import { useLocation, useNavigate, useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";

import { errorMessage } from "../admin/UserDialogs";
import {
  type FaceState,
  FaceTile,
  OwnerPersonPicker,
  personName,
  ReviewDock,
  STATES,
  useReview,
} from "../admin/FaceCleanup";
import { type Face, faceRepair, faceThumbnail, type FlaggedFace } from "../admin/faceRepair";
import ConfirmDialog from "../components/ConfirmDialog";
import { toast } from "../components/Toast";

const PAGE = 48;

/**
 * a person's faces under review. the guided review starts from the faces the scan flagged, each going
 * to its suggested owner; the manual one lists every face and keeps them unless an action is chosen.
 */
// gallery's scan page lives on the overview here, and gallery sends its old declined page to resolutions.
const MOVED: Record<string, string> = {
  "/admin/face-cleanup/scan": "/admin/face-cleanup",
  "/admin/face-cleanup/declined": "/admin/face-cleanup/resolutions",
};

export default function AdminFaceReview() {
  const location = useLocation();
  const moved = untrack(() => MOVED[location.pathname.replace(/\/$/, "")]);
  if (moved) {
    useNavigate()(moved, { replace: true });
    return null;
  }
  return <Review />;
}

function Review() {
  const params = useParams<{ personId: string }>();
  const location = useLocation();
  const manual = untrack(() => location.pathname.includes("/people/"));
  const navigate = useNavigate();
  const [person, setPerson] = createSignal<{
    name: string;
    ownerId: string;
    faceCount: number;
    thumbnailFaceId: string | null;
  }>();
  const [faces, setFaces] = createSignal<(Face | FlaggedFace)[]>([]);
  const [more, setMore] = createSignal(false);
  const [page, setPage] = createSignal(0);
  const [picking, setPicking] = createSignal<"move" | "cluster">();
  const [busy, setBusy] = createSignal(false);
  const [detaching, setDetaching] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [names, setNames] = createSignal<Record<string, string>>({});
  const review = useReview(() => (manual ? undefined : "owner"));

  const owners = createMemo(() =>
    Object.fromEntries(faces().flatMap((f) => ("suspectedOwnerId" in f ? [[f.assetFaceId, f.suspectedOwnerId]] : []))),
  );

  const loadPage = async (next: number) => {
    const result = await faceRepair.cluster(params.personId, next, PAGE);
    setFaces((current) => (next === 0 ? result.faces : [...current, ...result.faces]));
    setMore(result.hasMore);
    setPage(next);
  };

  onSettled(() => {
    void (async () => {
      try {
        const meta = await faceRepair.person(params.personId);
        setPerson(meta);
        if (manual) {
          await loadPage(0);
        } else {
          const { flaggedFaces } = await faceRepair.flagged(params.personId);
          setFaces(flaggedFaces);
          // the suggested owners' names, for the badges.
          const latest = await faceRepair.latest();
          const entry = latest?.persons.find((p) => p.personId === params.personId);
          setNames(
            Object.fromEntries((entry?.suspectedOwners ?? []).map((o) => [o.ownerPersonId, personName(o.ownerName)])),
          );
        }
      } catch (error) {
        toast(errorMessage(error));
      } finally {
        setLoaded(true);
      }
    })();
  });

  const order = () => faces().map((f) => f.assetFaceId);

  const act = (state: FaceState) => {
    if (state === "other") {
      setPicking("move");
      return;
    }
    review.assign({ state });
  };

  const tally = createMemo(() => {
    const counts: Partial<Record<FaceState, number>> = {};
    for (const face of faces()) {
      const plan = review.stateOf(face.assetFaceId);
      if (plan) counts[plan.state] = (counts[plan.state] ?? 0) + 1;
    }
    const parts = (Object.keys(counts) as FaceState[]).map(
      (state) => `${counts[state]} ${STATES[state].label.toLowerCase()}`,
    );
    return parts.length
      ? parts.join(" · ")
      : manual
        ? "Every face stays, select faces to act on them"
        : "Nothing to apply";
  });

  const apply = async () => {
    const request = review.request(params.personId, order(), owners());
    const empty =
      !request.moveToPerson?.length &&
      ![request.stay, request.lock, request.detach, request.unknown].some((l) => l?.length);
    if (empty) return;
    if (request.detach?.length && !detaching()) {
      setDetaching(true);
      return;
    }
    setDetaching(false);
    setBusy(true);
    try {
      const result = await faceRepair.resolve(request);
      toast(
        [
          result.moved && `${result.moved} moved`,
          result.declined && `${result.declined} kept`,
          result.locked && `${result.locked} locked`,
          result.unknown && `${result.unknown} to a new person`,
          result.detached && `${result.detached} removed`,
          result.skipped && `${result.skipped} skipped`,
        ]
          .filter(Boolean)
          .join(", ") || "Nothing changed",
      );
      navigate(manual ? "/admin/face-cleanup/people" : "/admin/face-cleanup");
    } catch (error) {
      toast(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  const moveCluster = async (destination: string) => {
    setBusy(true);
    try {
      const result = await faceRepair.resolve({
        personId: params.personId,
        entireCluster: { destinationPersonId: destination },
      });
      toast(`${result.moved} moved${result.skipped ? `, ${result.skipped} skipped` : ""}`);
      navigate(manual ? "/admin/face-cleanup/people" : "/admin/face-cleanup");
    } catch (error) {
      toast(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  const actions: FaceState[] = manual
    ? ["other", "lock", "unknown", "detach"]
    : ["owner", "other", "stay", "lock", "unknown", "detach"];

  return (
    <>
      <Title>Face cleanup · Administration · Imora</Title>
      <div class="flex flex-col gap-6">
        <a class="btn-quiet w-fit gap-1.5 px-2" href={manual ? "/admin/face-cleanup/people" : "/admin/face-cleanup"}>
          <IconArrowLeft class="size-4" /> {manual ? "People" : "Scan results"}
        </a>
        <div class="flex flex-wrap items-center gap-4">
          <span class="size-16 overflow-hidden rounded-full bg-fill dark:bg-fill-dark">
            <Show when={person()?.thumbnailFaceId}>
              <img class="size-full object-cover" src={faceThumbnail(person()!.thumbnailFaceId!)} alt="" />
            </Show>
          </span>
          <div class="min-w-0 flex-1">
            <h1 class="display text-3xl">Reviewing {personName(person()?.name)}</h1>
            <p class="mt-1 text-sm muted">
              {person()?.faceCount ?? 0} faces{manual ? "" : ` · ${faces().length} flagged`}. Tap to select, shift-tap
              for a range.
            </p>
          </div>
          <button class="btn-secondary" disabled={busy()} onClick={() => setPicking("cluster")}>
            Move entire cluster
          </button>
        </div>

        <Show when={loaded()} fallback={<p class="muted">Loading...</p>}>
          <Show
            when={faces().length}
            fallback={<p class="muted">{manual ? "No faces to review." : "No flagged faces left for this person."}</p>}
          >
            <div class="grid grid-cols-[repeat(auto-fill,minmax(110px,1fr))] gap-3">
              <For each={faces()}>
                {(face) => {
                  const plan = () => review.stateOf(face.assetFaceId);
                  const destination = () => {
                    const p = plan();
                    if (p?.state === "other") return p.destination?.name;
                    if (p?.state === "owner" && "suspectedOwnerId" in face) return names()[face.suspectedOwnerId];
                    return undefined;
                  };
                  return (
                    <FaceTile
                      face={face}
                      state={plan()?.state}
                      destination={destination()}
                      selected={review.selected().includes(face.assetFaceId)}
                      onToggle={(event) => review.toggle(face.assetFaceId, event, order())}
                    />
                  );
                }}
              </For>
            </div>
            <div class="flex gap-2">
              <button class="btn-quiet text-sm" onClick={() => review.setSelected(order())}>
                Select all {faces().length}
              </button>
              <Show when={manual && more()}>
                <button class="btn-quiet text-sm" onClick={() => void loadPage(page() + 1)}>
                  Load more
                </button>
              </Show>
            </div>
          </Show>
        </Show>

        <ReviewDock
          selected={review.selected().length}
          actions={actions}
          tally={tally()}
          busy={busy()}
          canApply={faces().length > 0}
          onAction={act}
          onUnmark={() => review.unmark()}
          onClear={() => review.setSelected([])}
          onApply={() => void apply()}
        />
      </div>

      <OwnerPersonPicker
        open={picking() !== undefined}
        ownerId={person()?.ownerId}
        exclude={params.personId}
        title={picking() === "cluster" ? "Move every face to..." : `Move ${review.selected().length} faces to...`}
        withLock={picking() === "move"}
        onPick={(target, lock) => {
          const kind = picking();
          setPicking(undefined);
          if (kind === "cluster") void moveCluster(target.id);
          else review.assign({ state: "other", destination: { ...target, lock } });
        }}
        onClose={() => setPicking(undefined)}
      />
      <ConfirmDialog
        open={detaching()}
        title="Remove faces for good?"
        confirm="Remove and apply"
        danger
        onConfirm={() => apply()}
        onClose={() => setDetaching(false)}
      >
        Faces marked as not a face are taken out of people and cannot be brought back from here.
      </ConfirmDialog>
    </>
  );
}
