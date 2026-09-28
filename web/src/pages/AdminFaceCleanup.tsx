import { Title } from "@solidjs/meta";
import { createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import IconScan from "~icons/tabler/scan";
import IconUsers from "~icons/tabler/users";
import IconHistory from "~icons/tabler/history";
import IconX from "~icons/tabler/x";
import IconSettings from "~icons/tabler/adjustments";

import { errorMessage } from "../admin/UserDialogs";
import { personName } from "../admin/FaceCleanup";
import { faceRepair, faceThumbnail, type Scan, type ScanPerson } from "../admin/faceRepair";
import ConfirmDialog from "../components/ConfirmDialog";
import Dialog from "../components/Dialog";
import { toast } from "../components/Toast";

const REASONS: Record<string, string> = {
  "over-cap": "Over capacity",
  named: "Named",
  "large-cluster": "Large",
  "multiple-owners": "Multiple owners",
  "bad-target": "Target also flagged",
};

const percent = (value: number) => `${Math.round(value * 100)}%`;

function Avatar(props: { face: string | null; size?: string }) {
  return (
    <span class={["shrink-0 overflow-hidden rounded-full bg-fill dark:bg-fill-dark", props.size ?? "size-10"]}>
      <Show when={props.face}>
        <img class="size-full object-cover" src={faceThumbnail(props.face!)} alt="" loading="lazy" />
      </Show>
    </span>
  );
}

/** gallery's admin face cleanup: a scan flags faces filed under the wrong person, then they are resolved. */
export default function AdminFaceCleanup() {
  const [scan, setScan] = createSignal<Scan | null>();
  const [advanced, setAdvanced] = createSignal(false);
  const [params, setParams] = createSignal({ maxDistance: 0.5, minFaces: 3, maxFlaggedFraction: 0.5 });
  const [excluded, setExcluded] = createSignal<string[]>([]);
  const [approving, setApproving] = createSignal(false);
  const [confirming, setConfirming] = createSignal(false);
  const [filter, setFilter] = createSignal("");
  let timer: ReturnType<typeof setTimeout> | undefined;
  let delay = 2000;

  const load = async () => {
    try {
      const latest = (await faceRepair.latest()) ?? null;
      setScan(latest);
      clearTimeout(timer);
      // gallery polls a running scan from two seconds, backing off to fifteen.
      if (latest && (latest.status === "pending" || latest.status === "running")) {
        timer = setTimeout(() => void load(), delay);
        delay = Math.min(delay * 1.5, 15_000);
      } else {
        delay = 2000;
      }
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  onSettled(() => {
    void load();
    faceRepair.defaults().then(setParams, () => {});
  });
  onCleanup(() => clearTimeout(timer));

  const running = () => scan()?.status === "pending" || scan()?.status === "running";
  const persons = () => scan()?.persons ?? [];
  const confident = createMemo(() => persons().filter((p) => p.recommendation === "confident"));
  const reviewFirst = createMemo(() => {
    const text = filter().trim().toLowerCase();
    return persons()
      .filter((p) => p.recommendation === "review-first")
      .filter(
        (p) =>
          !text ||
          personName(p.personName).toLowerCase().includes(text) ||
          p.suspectedOwners.some((o) => personName(o.ownerName).toLowerCase().includes(text)),
      );
  });
  const approved = () => confident().filter((p) => !excluded().includes(p.personId));

  const start = async (withParams?: boolean) => {
    try {
      await faceRepair.scan(withParams ? params() : undefined);
      setAdvanced(false);
      delay = 2000;
      await load();
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  // gallery's bulk approve: each person's flagged faces go to the owner the scan suggests.
  const approve = async () => {
    setApproving(true);
    let failed = 0;
    let moved = 0;
    for (const person of approved()) {
      try {
        const { flaggedFaces } = await faceRepair.flagged(person.personId);
        const groups = new Map<string, string[]>();
        for (const face of flaggedFaces)
          groups.set(face.suspectedOwnerId, [...(groups.get(face.suspectedOwnerId) ?? []), face.assetFaceId]);
        if (groups.size === 0) continue;
        const result = await faceRepair.resolve({
          personId: person.personId,
          moveToPerson: [...groups].map(([destinationPersonId, faceIds]) => ({ destinationPersonId, faceIds })),
        });
        moved += result.moved;
      } catch {
        failed++;
      }
    }
    setApproving(false);
    toast(failed ? `Moved ${moved} faces, ${failed} people could not be resolved` : `Moved ${moved} faces`);
    setExcluded([]);
    await load();
  };

  const dismiss = async (person: ScanPerson) => {
    if (!confirm(`Stop flagging ${personName(person.personName)} for these owners?`)) return;
    try {
      await faceRepair.dismiss(
        person.personId,
        person.suspectedOwners.map((o) => o.ownerPersonId),
      );
      await load();
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  const Owners = (props: { person: ScanPerson }) => (
    <Show when={props.person.suspectedOwners.length} fallback={<span class="muted">No clean owner</span>}>
      <For each={props.person.suspectedOwners.slice(0, 2)}>
        {(owner) => (
          <span class={["inline-flex items-center gap-1.5", owner.ownerMissing ? "text-danger" : ""]}>
            <Avatar face={owner.thumbnailFaceId} size="size-6" /> {personName(owner.ownerName)}
            <span class="muted">({owner.count})</span>
          </span>
        )}
      </For>
    </Show>
  );

  return (
    <>
      <Title>Face cleanup · Administration · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 class="display text-4xl">Face cleanup</h1>
            <p class="mt-2 max-w-2xl text-[15px] muted">
              A scan looks for faces filed under the wrong person: a face whose closest look-alikes mostly belong to
              someone else of the same owner is flagged, so you can move it where it belongs.
            </p>
          </div>
          <div class="flex gap-2">
            <a class="btn-secondary gap-1.5" href="/admin/face-cleanup/people">
              <IconUsers class="size-4" /> Browse people
            </a>
            <a class="btn-secondary gap-1.5" href="/admin/face-cleanup/resolutions">
              <IconHistory class="size-4" /> Resolutions
            </a>
          </div>
        </div>

        <section class="surface flex flex-col gap-4 p-5">
          <div class="flex flex-wrap items-center gap-3">
            <IconScan class="size-6 text-lavender" />
            <div class="min-w-0 flex-1">
              <Show when={scan() !== undefined} fallback={<p class="muted">Loading...</p>}>
                <Show when={scan()} fallback={<p class="font-medium">No scan yet</p>}>
                  {(current) => (
                    <>
                      <p class="font-medium">
                        {current().status === "completed"
                          ? persons().length
                            ? `${persons().reduce((sum, p) => sum + p.flagged, 0)} flagged faces across ${persons().length} ${persons().length === 1 ? "person" : "people"}`
                            : "Nothing to clean up"
                          : current().status === "failed"
                            ? "The last scan failed"
                            : "Scanning faces..."}
                      </p>
                      <p class="text-sm muted">
                        Last scan {new Date(current().createdAt).toLocaleString()}
                        {current().error ? ` · ${current().error}` : ""}
                      </p>
                    </>
                  )}
                </Show>
              </Show>
            </div>
            <button class="btn-quiet gap-1.5" disabled={running()} onClick={() => setAdvanced(true)}>
              <IconSettings class="size-4" /> Advanced
            </button>
            <button class="btn-primary" disabled={running()} onClick={() => void start()}>
              {scan() ? "Re-scan" : "Run first scan"}
            </button>
          </div>
          <Show when={running() && scan()?.progress}>
            {(progress) => (
              <div>
                <div class="h-2 overflow-hidden rounded-full bg-fill dark:bg-fill-dark">
                  <div
                    class="h-full rounded-full bg-lavender transition-all"
                    style={{ width: `${progress().total ? (progress().scanned / progress().total) * 100 : 0}%` }}
                  />
                </div>
                <p class="mt-1 text-xs muted">
                  {progress().scanned.toLocaleString()} of {progress().total.toLocaleString()} faces
                </p>
              </div>
            )}
          </Show>
        </section>

        <Show when={!running() && confident().length}>
          <section>
            <div class="mb-2 flex flex-wrap items-center gap-3 px-1">
              <div class="flex-1">
                <h2 class="display text-xl">Safe to re-home</h2>
                <p class="text-sm muted">
                  {approved().length} of {confident().length} will be approved
                  {excluded().length ? ` · ${excluded().length} excluded` : ""}
                </p>
              </div>
              <button
                class="btn-primary"
                disabled={!approved().length || approving()}
                onClick={() => setConfirming(true)}
              >
                {approving()
                  ? "Approving..."
                  : `Approve ${approved().length === confident().length ? "all " : ""}${approved().length}`}
              </button>
            </div>
            <div class="flex flex-wrap gap-2">
              <For each={confident()}>
                {(person) => (
                  <div
                    class={[
                      "flex items-center gap-2 rounded-full border border-hairline bg-card py-1 pl-1 pr-2 dark:(border-hairline-dark bg-panel)",
                      excluded().includes(person.personId) ? "opacity-45" : "",
                    ]}
                  >
                    <a class="flex items-center gap-2" href={`/admin/face-cleanup/${person.personId}`}>
                      <Avatar face={person.thumbnailFaceId} size="size-8" />
                      <span class="text-sm">
                        {personName(person.personName)}{" "}
                        <span class="muted">
                          · {person.flagged} → {personName(person.suspectedOwners[0]?.ownerName)}
                        </span>
                      </span>
                    </a>
                    <button
                      class="grid size-6 place-items-center rounded-full hover:bg-fill dark:hover:bg-fill-dark"
                      aria-label="Exclude from this batch"
                      onClick={() =>
                        setExcluded((list) =>
                          list.includes(person.personId)
                            ? list.filter((x) => x !== person.personId)
                            : [...list, person.personId],
                        )
                      }
                    >
                      <IconX class="size-3.5" />
                    </button>
                  </div>
                )}
              </For>
            </div>
          </section>
        </Show>

        <Show when={!running() && persons().some((p) => p.recommendation === "review-first")}>
          <section>
            <div class="mb-2 flex flex-wrap items-center gap-3 px-1">
              <div class="flex-1">
                <h2 class="display text-xl">Review first</h2>
                <p class="text-sm muted">
                  Named people, big clusters and faces pointing at several owners need a look.
                </p>
              </div>
              <input
                class="field max-w-60"
                placeholder="Search person or owner"
                value={filter()}
                onInput={(e) => setFilter(e.currentTarget.value)}
              />
            </div>
            <div class="list-card">
              <For each={reviewFirst()} fallback={<p class="px-5 py-4 text-sm muted">No results match this filter.</p>}>
                {(person) => (
                  <div class="group flex flex-wrap items-center gap-4 px-4 py-3">
                    <a class="flex min-w-0 flex-1 items-center gap-3" href={`/admin/face-cleanup/${person.personId}`}>
                      <Avatar face={person.thumbnailFaceId} />
                      <span class="min-w-0">
                        <span class="block truncate font-medium">{personName(person.personName)}</span>
                        <span class="block text-xs muted">
                          {person.faceCount} faces · {person.flagged} flagged ({percent(person.flaggedFraction)})
                        </span>
                      </span>
                    </a>
                    <span class="flex flex-wrap items-center gap-3 text-sm">
                      <Owners person={person} />
                    </span>
                    <span class="flex flex-wrap gap-1">
                      <For each={person.reviewReasons}>
                        {(reason) => <span class="chip text-xs">{REASONS[reason] ?? reason}</span>}
                      </For>
                    </span>
                    <button class="btn-quiet text-sm" onClick={() => void dismiss(person)}>
                      Dismiss
                    </button>
                  </div>
                )}
              </For>
            </div>
          </section>
        </Show>
      </div>

      <Dialog
        open={advanced()}
        title="Scan settings"
        onClose={() => setAdvanced(false)}
        footer={
          <>
            <button class="btn-quiet" onClick={() => faceRepair.defaults().then(setParams, () => {})}>
              Reset to defaults
            </button>
            <button class="btn-primary" onClick={() => void start(true)}>
              Run scan
            </button>
          </>
        }
      >
        <div class="flex flex-col gap-4">
          <label class="flex flex-col gap-1.5">
            <span class="text-sm font-medium">Match sensitivity</span>
            <input
              class="field"
              type="number"
              min="0.1"
              max="1"
              step="0.05"
              value={params().maxDistance}
              onInput={(e) => setParams({ ...params(), maxDistance: Number(e.currentTarget.value) })}
            />
            <span class="text-xs muted">How far a look-alike may be to count as a vote.</span>
          </label>
          <label class="flex flex-col gap-1.5">
            <span class="text-sm font-medium">Matching faces required</span>
            <input
              class="field"
              type="number"
              min="1"
              step="1"
              value={params().minFaces}
              onInput={(e) => setParams({ ...params(), minFaces: Number(e.currentTarget.value) })}
            />
            <span class="text-xs muted">Votes another person needs before a face is flagged.</span>
          </label>
          <label class="flex flex-col gap-1.5">
            <span class="text-sm font-medium">Contamination cap</span>
            <input
              class="field"
              type="number"
              min="0"
              max="1"
              step="0.05"
              value={params().maxFlaggedFraction}
              onInput={(e) => setParams({ ...params(), maxFlaggedFraction: Number(e.currentTarget.value) })}
            />
            <span class="text-xs muted">Past this share of flagged faces, a person is only offered for review.</span>
          </label>
        </div>
      </Dialog>

      <ConfirmDialog
        open={confirming()}
        title={`Approve ${approved().length} people?`}
        confirm={`Approve ${approved().length}`}
        onConfirm={async () => {
          setConfirming(false);
          await approve();
        }}
        onClose={() => setConfirming(false)}
      >
        Their flagged faces move to the person the scan suggests for each of them.
      </ConfirmDialog>
    </>
  );
}
